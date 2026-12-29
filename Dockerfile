# ---- build ----
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY ui ./ui
COPY digent.example.toml sources.toml knowledge.toml ./
COPY certs ./certs
RUN cargo build --release --locked --bin digent
RUN mkdir /config

# ---- run ----
# Distroless: glibc, OpenSSL, certificates and time zones; no shell, no package manager.
FROM gcr.io/distroless/cc-debian12
COPY --from=build /src/target/release/digent /usr/local/bin/digent
COPY --from=build --chown=10001:10001 /config /config
WORKDIR /config
USER 10001:10001
ENV DIGENT_CONFIG=/config/digent.toml \
    DIGENT_NO_BROWSER=1 \
    TZ=Asia/Kolkata
EXPOSE 8080
VOLUME ["/config"]
HEALTHCHECK --interval=60s --timeout=5s --start-period=20s CMD ["/usr/local/bin/digent", "health"]
ENTRYPOINT ["/usr/local/bin/digent"]
CMD ["serve"]
