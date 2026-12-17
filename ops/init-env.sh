#!/usr/bin/env bash
# Prepares .env for the beginner setup (docs/betrieb/einsteiger.md) and the
# local test (README): the bundled login provider Pocket ID and database,
# random secrets, and the two domains. Only the OIDC client from Pocket ID is
# left to fill in.
#   ops/init-env.sh flowy.example.com id.example.com
#   ops/init-env.sh flowy.test id.flowy.test   # local test, see README
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
  echo "Usage: ops/init-env.sh <domain of flowy> <domain of the login>" >&2
  echo "  e.g. ops/init-env.sh flowy.example.com id.example.com" >&2
  exit 1
}

[ $# -eq 2 ] || usage
domain=$1
id_domain=$2
for name in "$domain" "$id_domain"; do
  [[ $name =~ ^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$ ]] ||
    { echo "Not a domain: $name" >&2; usage; }
done
[ "$domain" != "$id_domain" ] || { echo "flowy and the login need two different domains." >&2; usage; }
if [ -e .env ]; then
  echo ".env exists already; nothing changed. Move it away to start over." >&2
  exit 1
fi
command -v openssl >/dev/null || { echo "openssl is missing." >&2; exit 1; }

# Replaces the value of KEY in .env; values are random or checked above, so
# they hold no characters awk would treat specially in a replacement.
set_value() {
  awk -v key="$1" -v value="$2" -F= '
    $1 == key { print key "=" value; found = 1; next } { print }
    END { if (!found) print key "=" value }
  ' .env > .env.new
  mv .env.new .env
}

umask 077
cp .env.example .env
password=$(openssl rand -hex 24)
set_value COMPOSE_PROFILES "pocket-id,db"
set_value DOMAIN "$domain"
set_value POCKET_ID_DOMAIN "$id_domain"
set_value OIDC_ISSUER_URL "https://$id_domain"
set_value COOKIE_SECRET "$(openssl rand -base64 32 | tr -- '+/' '-_')"
set_value POCKET_ID_ENCRYPTION_KEY "$(openssl rand -base64 32)"
set_value POSTGRES_PASSWORD "$password"
set_value DATABASE_URL "postgres://flowy:$password@postgres:5432/flowy"
chmod 600 .env

echo "Created .env for https://$domain with the login at https://$id_domain."
echo "Next: docker compose up -d --build, then set up Pocket ID (docs/betrieb/einsteiger.md; for the local test the README)."
