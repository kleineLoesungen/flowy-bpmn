#!/bin/sh
# Serves the built editor (`npm run build`) on 4173, signed in as a test user.
# Usage: preview.sh <user> <admin true|false> <roles, comma separated>
HERE=$(cd "$(dirname "$0")" && pwd)
pkill -f "vite preview" || true
sleep 1
cd "$HERE/../apps/bpmn/editor" || exit 1
FLOWY_DEV_USER=$1 FLOWY_DEV_ADMIN=$2 FLOWY_DEV_ROLES=$3 \
  nohup npx vite preview --port 4173 --strictPort > "${LOGS:-/tmp}/preview.log" 2>&1 &
for _ in $(seq 1 60); do
  curl -sf http://localhost:4173/ > /dev/null && break
  sleep 0.5
done
