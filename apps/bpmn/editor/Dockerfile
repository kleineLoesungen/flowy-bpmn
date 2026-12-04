# Builds the editor and serves the static files with static-web-server (Rust).
FROM node:25-alpine AS build
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY . .
RUN npm run build

FROM joseluisq/static-web-server:2.44.3
COPY --from=build /app/dist /public
ENV SERVER_ROOT=/public \
    SERVER_PORT=8080 \
    SERVER_HEALTH=true \
    SERVER_LOG_LEVEL=info
EXPOSE 8080
USER 65534:65534
