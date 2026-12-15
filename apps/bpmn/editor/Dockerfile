# Builds the editor and serves the static files with static-web-server (Rust).
FROM node:26-alpine AS build
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY . .
RUN npm run build
# The API reference at /api/docs (ADR 24), from the specs of this very build;
# "specs" is the repository root (compose.yml, additional_contexts).
COPY --from=specs apps/bpmn/engine/openapi.yaml /specs/apps/bpmn/engine/openapi.yaml
COPY --from=specs apps/bpmn/store/openapi.yaml /specs/apps/bpmn/store/openapi.yaml
COPY --from=specs apps/bpmn/exporter/openapi.yaml /specs/apps/bpmn/exporter/openapi.yaml
COPY --from=specs core/directory/openapi.yaml /specs/core/directory/openapi.yaml
COPY --from=specs core/notify/openapi.yaml /specs/core/notify/openapi.yaml
COPY --from=specs core/keys/openapi.yaml /specs/core/keys/openapi.yaml
RUN node scripts/api-docs.mjs /specs dist/api/docs

FROM joseluisq/static-web-server:2.44.3
COPY --from=build /app/dist /public
ENV SERVER_ROOT=/public \
    SERVER_PORT=8080 \
    SERVER_HEALTH=true \
    SERVER_LOG_LEVEL=info
EXPOSE 8080
USER 65534:65534
