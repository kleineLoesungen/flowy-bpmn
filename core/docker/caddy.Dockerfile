# The gateway with its configuration built in, so `docker compose up -d --build`
# notices a changed Caddyfile or app route and recreates Caddy; a file mounted
# instead stays at its old content once git replaces it. Build context is the
# repository root; every app brings its routes as apps/<app>/<app>.caddy.
FROM caddy:2.11.9-alpine
COPY core/caddy/Caddyfile /etc/caddy/Caddyfile
COPY apps/*/*.caddy /etc/caddy/apps/
