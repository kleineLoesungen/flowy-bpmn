# Builds one binary of the Cargo workspace into a minimal image that runs as non-root.
# Build context is the repository root; PACKAGE selects the crate, e.g. flowy-store.
FROM rust:1-bookworm AS build
ARG PACKAGE
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p "${PACKAGE}" \
    && cp "target/release/${PACKAGE}" /service

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /service /service
ENV PORT=8080
EXPOSE 8080
ENTRYPOINT ["/service"]
