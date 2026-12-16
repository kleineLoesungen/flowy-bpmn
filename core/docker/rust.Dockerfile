# Builds the binaries of the Cargo workspace and puts one into a minimal image
# that runs as non-root. Build context is the repository root; PACKAGE selects
# the binary, e.g. flowy-store.
#
# The build stage does not depend on PACKAGE, so all services share one build
# instead of compiling the workspace once each. The cache mounts keep the
# crates.io registry and the compiled crates between builds: a rebuild compiles
# only what changed. `docker builder prune` clears them.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,id=flowy-cargo-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=flowy-cargo-target,target=/src/target,sharing=locked \
    cargo build --release --locked --workspace --bins \
    && mkdir /out \
    && find target/release -maxdepth 1 -type f -executable -name 'flowy-*' -exec cp {} /out/ \;

FROM gcr.io/distroless/cc-debian12:nonroot
ARG PACKAGE
COPY --from=build /out/${PACKAGE} /service
ENV PORT=8080
EXPOSE 8080
ENTRYPOINT ["/service"]
