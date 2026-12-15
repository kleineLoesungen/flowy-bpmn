#!/usr/bin/env bash
# Checks a running flowy (docs/betrieb): the settings in .env, the
# containers, the database, the services behind the gateway, the domain with
# HTTPS, the login provider, mail and the backups. Says what is wrong and how
# to fix it; exits with 1 if anything must be fixed.
#   ops/check.sh
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

failed=0
warned=0
# Colours only on a terminal.
if [ -t 1 ]; then green=$'\033[32m' yellow=$'\033[33m' red=$'\033[31m' plain=$'\033[0m'; else green='' yellow='' red='' plain=''; fi
ok() { printf '  %s✓%s %s\n' "$green" "$plain" "$1"; }
warn() { printf '  %s!%s %s\n' "$yellow" "$plain" "$1"; warned=$((warned + 1)); }
fail() { printf '  %s✗%s %s\n' "$red" "$plain" "$1"; failed=$((failed + 1)); }
section() { printf '\n%s\n' "$1"; }

# The value of KEY in .env, without surrounding quotes; .env is never run as
# a script, since values like MAIL_FROM hold characters a shell would act on.
value() {
  local line
  line=$(grep -E "^$1=" .env | tail -n 1) || true
  line=${line#*=}
  line=${line%\"}
  line=${line#\"}
  printf '%s' "$line"
}

profile_on() { [[ ",$(value COMPOSE_PROFILES)," == *",$1,"* ]]; }

# Empty, or still the value of .env.example.
placeholder() { [ -z "$1" ] || [ "$1" = "change-me" ] || [[ $1 == *example.com* ]]; }

check_settings() {
  section "Einstellungen (.env)"
  if [ ! -f .env ]; then
    fail ".env fehlt: cp .env.example .env oder ops/init-env.sh <domain> <login-domain>"
    return 1
  fi
  local mode
  mode=$(stat -c %a .env 2>/dev/null || echo 600)
  if [ "${mode: -1}" != 0 ]; then
    warn ".env ist für alle lesbar: chmod 600 .env"
  fi
  local key
  for key in DOMAIN OIDC_ISSUER_URL OIDC_CLIENT_ID OIDC_CLIENT_SECRET COOKIE_SECRET DATABASE_URL; do
    if placeholder "$(value "$key")"; then
      fail "$key ist nicht gesetzt"
    fi
  done
  local cookie bytes
  cookie=$(value COOKIE_SECRET)
  bytes=$(printf '%s' "$cookie" | tr -- '-_' '+/' | base64 -d 2>/dev/null | wc -c)
  if ! placeholder "$cookie" && [ "$bytes" != 16 ] && [ "$bytes" != 24 ] && [ "$bytes" != 32 ]; then
    fail "COOKIE_SECRET muss 32 zufällige Bytes sein: openssl rand -base64 32 | tr -- '+/' '-_'"
  fi
  if profile_on pocket-id; then
    placeholder "$(value POCKET_ID_DOMAIN)" && fail "POCKET_ID_DOMAIN ist nicht gesetzt"
    [ -n "$(value POCKET_ID_ENCRYPTION_KEY)" ] || fail "POCKET_ID_ENCRYPTION_KEY ist nicht gesetzt: openssl rand -base64 32"
    if [ "$(value OIDC_ISSUER_URL)" != "https://$(value POCKET_ID_DOMAIN)" ]; then
      warn "OIDC_ISSUER_URL ist nicht https://$(value POCKET_ID_DOMAIN), obwohl Pocket ID mitläuft"
    fi
  fi
  if profile_on db; then
    local password
    password=$(value POSTGRES_PASSWORD)
    placeholder "$password" && fail "POSTGRES_PASSWORD ist nicht gesetzt"
    if [[ $(value DATABASE_URL) != "postgres://flowy:$password@postgres:5432/flowy" ]]; then
      warn "DATABASE_URL passt nicht zur mitgelieferten Datenbank: postgres://flowy:<POSTGRES_PASSWORD>@postgres:5432/flowy"
    fi
  fi
  if docker compose config --quiet 2>/dev/null; then
    ok "compose.yml und .env passen zusammen"
  else
    fail "docker compose config meldet Fehler: docker compose config"
  fi
  [ "$failed" -eq 0 ] && ok "alle nötigen Werte gesetzt"
  return 0
}

check_containers() {
  section "Container"
  local expected running service
  # One-shot services only prepare folders and are done.
  expected=$(docker compose config --services 2>/dev/null | grep -vx -e pocket-id-volumes -e backup-folder)
  running=$(docker compose ps --services --status running 2>/dev/null)
  if [ -z "$running" ]; then
    fail "flowy läuft nicht: docker compose up -d --build"
    return 1
  fi
  local missing=0
  for service in $expected; do
    if grep -qx "$service" <<<"$running"; then
      continue
    fi
    fail "$service läuft nicht: docker compose up -d, Gründe zeigt docker compose logs $service"
    missing=1
  done
  local unhealthy
  unhealthy=$(docker compose ps --format '{{.Service}} {{.Health}}' 2>/dev/null | awk '$2 == "unhealthy" { print $1 }')
  for service in $unhealthy; do
    fail "$service meldet sich krank: docker compose logs $service"
  done
  [ "$missing" -eq 0 ] && [ -z "$unhealthy" ] && ok "alle $(wc -l <<<"$running") Container laufen"
  return 0
}

check_database() {
  section "Datenbank"
  if docker compose run --rm --no-deps -T --entrypoint sh backup -c 'pg_isready -q -d "$DATABASE_URL"' >/dev/null 2>&1; then
    ok "erreichbar über DATABASE_URL"
  else
    fail "nicht erreichbar über DATABASE_URL: Adresse, Benutzer und Passwort prüfen"
  fi
}

check_services() {
  section "Dienste hinter dem Gateway"
  local service path broken=0
  if ! docker compose ps --services --status running 2>/dev/null | grep -qx caddy; then
    warn "übersprungen, das Gateway (caddy) läuft nicht"
    return
  fi
  for service in directory keys notify store engine exporter mcp editor; do
    # The Rust services share /health (flowy_runtime); the editor serves its page.
    path=health
    [ "$service" = editor ] && path=""
    if ! docker compose exec -T caddy wget -q -T 5 -O /dev/null "http://$service:8080/$path" 2>/dev/null; then
      fail "$service antwortet nicht: docker compose logs $service"
      broken=1
    fi
  done
  [ "$broken" -eq 0 ] && ok "alle Dienste antworten"
}

check_domain() {
  section "Domain und HTTPS"
  local domain code
  domain=$(value DOMAIN)
  if placeholder "$domain"; then
    warn "übersprungen, DOMAIN fehlt"
    return
  fi
  if ! getent hosts "$domain" >/dev/null; then
    fail "$domain ist im DNS nicht zu finden: A- bzw. AAAA-Eintrag auf diesen Server setzen"
    return
  fi
  code=$(curl -sS -o /dev/null -w '%{http_code}' --max-time 15 "https://$domain/" 2>&1)
  if [[ $code =~ ^[23][0-9][0-9]$ ]]; then
    ok "https://$domain antwortet mit gültigem Zertifikat"
  else
    fail "https://$domain antwortet nicht richtig ($code): Ports 80 und 443 offen? docker compose logs caddy"
  fi
}

check_login() {
  section "Login-Anbieter"
  local issuer discovery
  issuer=$(value OIDC_ISSUER_URL)
  if placeholder "$issuer"; then
    warn "übersprungen, OIDC_ISSUER_URL fehlt"
    return
  fi
  discovery=$(curl -sS --max-time 15 "${issuer%/}/.well-known/openid-configuration" 2>&1)
  if grep -q "\"issuer\":\"${issuer%/}/\{0,1\}\"" <<<"${discovery// /}"; then
    ok "$issuer ist erreichbar"
  else
    fail "$issuer liefert keine OIDC-Konfiguration: Adresse prüfen, bei Pocket ID docker compose logs pocket-id"
  fi
  if placeholder "$(value OIDC_CLIENT_ID)"; then
    fail "OIDC-Client fehlt: beim Login-Anbieter anlegen, Callback https://$(value DOMAIN)/oauth2/callback"
  fi
}

check_mail() {
  section "Benachrichtigungen (optional)"
  local smtp host port
  smtp=$(value SMTP_URL)
  if [ -z "$smtp" ]; then
    ok "Mail ist aus (SMTP_URL leer); flowy braucht keine Mail"
  elif [[ $smtp =~ ^(smtps?)://([^@/]*@)?([^:/?]+)(:([0-9]+))? ]]; then
    host=${BASH_REMATCH[3]}
    port=${BASH_REMATCH[5]:-$([ "${BASH_REMATCH[1]}" = smtps ] && echo 465 || echo 587)}
    if timeout 5 bash -c ":</dev/tcp/$host/$port" 2>/dev/null; then
      ok "Mailserver $host:$port erreichbar"
    else
      fail "Mailserver $host:$port nicht erreichbar: SMTP_URL und Firewall prüfen"
    fi
    [ -n "$(value MAIL_FROM)" ] || fail "MAIL_FROM ist nicht gesetzt"
  else
    fail "SMTP_URL hat nicht die Form smtps://benutzer:passwort@host:465"
  fi
  if [ -n "$(value NOTIFY_VAPID_PRIVATE_KEY)" ]; then
    ok "Web Push ist an"
  else
    ok "Web Push ist aus (NOTIFY_VAPID_PRIVATE_KEY leer)"
  fi
}

check_backups() {
  section "Sicherung"
  local folder newest age
  folder=$(value BACKUP_DIR)
  folder=${folder:-./backups}
  newest=$(find "$folder" -mindepth 1 -maxdepth 1 -type d -name '????-??-??_????' 2>/dev/null | sort | tail -n 1)
  if [ -z "$newest" ]; then
    warn "noch keine Sicherung in $folder: ops/backup.sh legt eine an"
    return
  fi
  age=$(( ($(date +%s) - $(stat -c %Y "$newest")) / 3600 ))
  if [ "$age" -le 36 ]; then
    ok "neueste Sicherung $(basename "$newest"), vor $age Stunden"
  else
    warn "neueste Sicherung ist $age Stunden alt: docker compose logs backup"
  fi
  if [ ! -w "$folder" ] && [ "$(stat -c %u "$folder")" != 65532 ]; then
    warn "$folder gehört nicht dem Sicherungsdienst: docker compose up -d backup-folder"
  fi
}

echo "flowy Selbstcheck"
if check_settings; then
  # Without running containers, nothing inside can answer.
  if check_containers; then
    check_database
    check_services
  fi
  check_domain
  check_login
  check_mail
  check_backups
fi
echo
if [ "$failed" -gt 0 ]; then
  echo "$failed Fehler, $warned Hinweise. Details: docs/betrieb/README.md"
  exit 1
fi
echo "Alles in Ordnung ($warned Hinweise)."
