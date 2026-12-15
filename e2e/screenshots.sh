#!/bin/sh
# Screenshots for the product page (docs/index.html, issue #40): fills the
# services from ./services.sh with a small German example and photographs it
# into docs/img. Not part of run_all.sh; run it when the app looks different.
#   DATABASE_URL=... e2e/screenshots.sh
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$HERE" || exit 1
DB=${DATABASE_URL:-postgres://flowy:flowy@localhost/flowy}
D=localhost:8081
admin() { curl -s -o /dev/null -H x-user-id:root -H x-user-admin:true -H content-type:application/json "$@"; }
sql() { psql "$DB" -q -c "$1" 2>&1 | grep -v NOTICE; }
sql 'TRUNCATE directory.deputies, directory.memberships, directory.roles, directory.users CASCADE; TRUNCATE store.processes, store.elements, store.data_fields, store.tags, store.credentials CASCADE; TRUNCATE engine.documents, engine.instance_values, engine.notify_outbox, engine.events, engine.waiting_tokens, engine.tasks, engine.instances, engine.definitions CASCADE; TRUNCATE keys.api_keys'
for u in "anna:Anna Berg" "max:Max Keller" "lea:Lea Wolf" "jan:Jan Roth"; do
  curl -s -o /dev/null -H "x-user-id: ${u%%:*}" -H "x-user-name: ${u##*:}" $D/internal/enrich
done
for r in "mitarbeitende:Mitarbeitende" "personal:Personal"; do
  admin -d "{\"key\":\"${r%%:*}\",\"name\":\"${r##*:}\"}" $D/directory/roles
done
for u in anna max lea jan; do
  admin -X PUT -d '{"roles":["mitarbeitende"]}' $D/directory/users/$u/roles
done
for u in max lea jan; do
  admin -X PUT -d '{"supervisorId":"anna"}' $D/directory/users/$u/supervisor
done
./preview.sh anna true everyone,mitarbeitende
DATABASE_URL=$DB python3 screenshots.py
