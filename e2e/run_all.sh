#!/bin/sh
# Runs every browser flow on fresh data and fails if one fails.
# Needs a debug build (`cargo build --workspace`), a built editor (`npm run build`),
# Postgres at DATABASE_URL and the services from ./services.sh.
# Each flow's output is in $LOGS/<flow>.log; screenshots land in this folder.
# The BPMN each flow saved is kept in $LOGS/xml and checked against the OMG
# schema at the end (check_xsd.py, issue #95).
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$HERE" || exit 1
DB=${DATABASE_URL:-postgres://flowy:flowy@localhost/flowy}
LOGS=${LOGS:-/tmp}
mkdir -p "$LOGS"
rm -rf "$LOGS/xml"
FIX=$HERE/../apps/bpmn/model/tests/fixtures/approval.bpmn
A='-H x-user-id:root -H x-user-admin:true -H content-type:application/json'
D=localhost:8081
FAILED=""
sql() { psql "$DB" -q -c "$1" 2>&1 | grep -v NOTICE; }
wipe() {
  sql 'TRUNCATE directory.deputies, directory.memberships, directory.roles, directory.users CASCADE; TRUNCATE store.processes, store.elements, store.data_fields, store.tags, store.credentials CASCADE; TRUNCATE engine.documents, engine.instance_values, engine.notify_outbox, engine.events, engine.waiting_tokens, engine.tasks, engine.instances, engine.definitions CASCADE; TRUNCATE keys.api_keys; TRUNCATE exporter.targets CASCADE; UPDATE store.working_hours SET start_minute = 480, end_minute = 960'
}
users() { for u in "$@"; do curl -s -o /dev/null -H "x-user-id: ${u%%:*}" -H "x-user-name: ${u##*:}" $D/internal/enrich; done; }
role() { curl -s -o /dev/null $A -d "{\"key\":\"$1\",\"name\":\"$2\"}" $D/directory/roles; }
member() { curl -s -o /dev/null $A -X PUT -d "{\"roles\":[$2]}" $D/directory/users/$1/roles; }
supervisor() { curl -s -o /dev/null $A -X PUT -d "{\"supervisorId\":\"$2\"}" $D/directory/users/$1/supervisor; }
base() { wipe; users dev:Dev bob:Bob; role antragsteller Antragsteller; role vorgesetzte Vorgesetzte; member dev '"antragsteller"'; }
processes() { sql 'TRUNCATE store.processes, store.elements, store.data_fields, store.tags, store.credentials CASCADE'; }
preview() { ./preview.sh "$@"; }
# flow <script> [args]: runs one flow and keeps the result.
flow() {
  name=$(basename "$1" .py)
  # Words among the arguments name the run, paths do not (editor_flow admin, editor_flow user).
  for arg in "$@"; do
    case "$arg" in */* | *.py) ;; *) name="$name-$arg" ;; esac
  done
  # The browser speaks German, as the people most flows act for; flowy follows
  # the browser's language unless a person picked one (issue #78).
  if LANGUAGE=de LANG=de_DE.UTF-8 python3 "$@" > "$LOGS/$name.log" 2>&1; then
    echo "ok      $name"
  else
    echo "FAILED  $name (see $LOGS/$name.log)"
    tail -n 15 "$LOGS/$name.log"
    FAILED="$FAILED $name"
  fi
  DATABASE_URL=$DB LOGS=$LOGS python3 check_xsd.py keep "$name"
}
# create <name>: creates a flow owned by antragsteller as dev; prints its id.
H='-H x-user-id:dev -H x-user-roles:everyone,antragsteller'
create() { curl -s $H -H content-type:application/json -d "{\"name\":\"$1\",\"ownerRole\":\"antragsteller\"}" localhost:8080/processes | python3 -c 'import json,sys;print(json.load(sys.stdin)["id"])'; }

wipe; users dev:Dev bob:Bob; preview dev true everyone; flow roles_flow.py
flow supervisor_flow.py
base; preview dev false everyone,antragsteller; flow ownership_flow.py member
preview bob false everyone; flow ownership_flow.py outsider
processes; preview dev true everyone,antragsteller; flow editor_flow.py "$FIX" admin
preview bob false everyone; flow editor_flow.py "$FIX" user
processes; preview dev false everyone,antragsteller; flow allowed_flow.py
flow catalog_flow.py
processes; preview dev false everyone,antragsteller; flow supervisor_lane_flow.py "$FIX"
member dev '"antragsteller","vorgesetzte"'; flow handover_flow.py

base; users boss:Boss dora:Dora; supervisor dev boss
curl -s -o /dev/null $H -H content-type:application/json -d '{"key":"antrag-stellen","name":"Antrag stellen"}' localhost:8080/elements
PID=$(create Urlaubsantrag)
echo "\"$PID\"" > /tmp/process_id
curl -s -o /dev/null $H -H content-type:application/xml -X PUT --data-binary @leave.bpmn localhost:8080/processes/$PID/draft
curl -s -o /dev/null $H -X POST localhost:8080/processes/$PID/versions
preview dev false everyone,antragsteller; flow engine_flow.py
flow overview_flow.py
flow mobile_flow.py
flow instance_flow.py
PID=$(create "Bestellung (Chaos)")
echo "$PID" > chaos.id; python3 make_chaos.py
curl -s -o /dev/null $H -H content-type:application/xml -X PUT --data-binary @chaos.bpmn localhost:8080/processes/$PID/draft
flow arrange_flow.py
flow withdraw_flow.py
flow settings_flow.py
base; flow lock_flow.py
base; users boss:Boss; supervisor dev boss; flow data_flow.py
base; users boss:Boss; supervisor dev boss; flow nav_flow.py
base; preview dev true everyone,antragsteller; users boss:Boss; supervisor dev boss; flow cleanup_flow.py
base; flow integration_flow.py
base; flow read_flow.py
base; flow call_flow.py
base; users boss:Boss; supervisor dev boss; preview dev false everyone,antragsteller; flow flows_instances_flow.py
base; users boss:Boss; supervisor dev boss; member bob '"antragsteller"'; flow assign_flow.py
base; flow api_keys_flow.py
base; flow exports_flow.py
base; flow language_flow.py
base; flow start_link_flow.py
base; preview dev true everyone,antragsteller; flow working_hours_flow.py
base; flow documentation_flow.py
base; preview dev true everyone,antragsteller; flow import_export_flow.py

if LOGS=$LOGS python3 check_xsd.py check > "$LOGS/xsd.log" 2>&1; then
  echo "ok      xsd ($(tail -n 1 "$LOGS/xsd.log"))"
else
  echo "FAILED  xsd (see $LOGS/xsd.log)"
  tail -n 15 "$LOGS/xsd.log"
  FAILED="$FAILED xsd"
fi

if [ -n "$FAILED" ]; then
  echo "Failed:$FAILED"
  exit 1
fi
echo "All flows passed."
