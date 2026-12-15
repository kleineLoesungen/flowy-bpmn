#!/bin/sh
# Starts directory (8081), store (8080), engine (8082), notify (8083), keys (8084), mcp (8085),
# exporter (8086) with a stand-in for Notion (8090) and an SMTP sink (2525) from the debug build (`cargo build --workspace`). Postgres must run
# and DATABASE_URL must point to it; logs go to $LOGS (default /tmp).
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$HERE")
BIN=$ROOT/target/debug
DB=${DATABASE_URL:-postgres://flowy:flowy@localhost/flowy}
LOGS=${LOGS:-/tmp}
mkdir -p "$LOGS"
pkill -f "$BIN/flowy-" || true
pkill -f smtp_sink.py || true
pkill -f fake_notion.py || true
sleep 1
# Push needs a key; a fresh one per run is fine for tests.
VAPID=${NOTIFY_VAPID_PRIVATE_KEY:-$("$BIN/flowy-notify" generate-vapid-key | sed 's/^NOTIFY_VAPID_PRIVATE_KEY=//')}
DATABASE_URL=$DB PORT=8081 ROLE_USAGE_URL="http://localhost:8080/internal/roles/{key}/usage" \
  nohup "$BIN/flowy-directory" > "$LOGS/directory.log" 2>&1 &
sleep 1
DATABASE_URL=$DB PORT=8080 DIRECTORY_URL=http://localhost:8081 ENGINE_URL=http://localhost:8082 \
  nohup "$BIN/flowy-store" > "$LOGS/store.log" 2>&1 &
nohup python3 "$HERE/smtp_sink.py" > "$LOGS/smtp.log" 2>&1 &
DATABASE_URL=$DB PORT=8083 DIRECTORY_URL=http://localhost:8081 PUBLIC_URL=https://flowy.test \
  NOTIFY_VAPID_PRIVATE_KEY=$VAPID SMTP_URL=smtp://127.0.0.1:2525 MAIL_FROM="flowy <flowy@example.com>" \
  MAIL_DIGEST_MINUTES=${MAIL_DIGEST_MINUTES:-1} nohup "$BIN/flowy-notify" > "$LOGS/notify.log" 2>&1 &
DATABASE_URL=$DB PORT=8082 STORE_URL=http://localhost:8080 DIRECTORY_URL=http://localhost:8081 \
  NOTIFY_URL=http://localhost:8083 PUBLIC_URL=https://flowy.test \
  nohup "$BIN/flowy-engine" > "$LOGS/engine.log" 2>&1 &
DATABASE_URL=$DB PORT=8084 nohup "$BIN/flowy-keys" > "$LOGS/keys.log" 2>&1 &
nohup python3 "$HERE/fake_notion.py" 8090 > "$LOGS/notion.log" 2>&1 &
DATABASE_URL=$DB PORT=8086 STORE_URL=http://localhost:8080 DIRECTORY_URL=http://localhost:8081 \
  PUBLIC_URL=https://flowy.test NOTION_API_URL=http://localhost:8090 EXPORT_INTERVAL_SECONDS=5 \
  nohup "$BIN/flowy-exporter" > "$LOGS/exporter.log" 2>&1 &
PORT=8085 STORE_URL=http://localhost:8080 ENGINE_URL=http://localhost:8082 ALLOWED_HOSTS=localhost:8085 \
  nohup "$BIN/flowy-mcp" > "$LOGS/mcp.log" 2>&1 &
# Ready once every service answers /health; a service that never does stops the run here
# instead of failing every flow later.
for port in 8081 8080 8083 8082 8084 8085 8086 8090; do
  ready=
  for _ in $(seq 1 60); do
    if curl -sf "http://localhost:$port/health" > /dev/null; then ready=1; break; fi
    sleep 0.5
  done
  [ -n "$ready" ] || { echo "Nothing answers on port $port, see the logs in $LOGS." >&2; exit 1; }
done
