# Official images via the AWS ECR Public mirror (avoids Docker Hub pull limits).
# ---- build ----
FROM public.ecr.aws/docker/library/rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY ui ./ui
COPY digent.example.toml sources.toml knowledge.toml ./
COPY certs ./certs
RUN cargo build --release --locked

# ---- run ----
FROM public.ecr.aws/docker/library/debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 tzdata \
    && rm -rf /var/lib/apt/lists/* && useradd -r -u 10001 -m digent
COPY --from=build /src/target/release/digent /usr/local/bin/digent
WORKDIR /config
RUN chown digent /config
USER digent
ENV DIGENT_CONFIG=/config/digent.toml \
    DIGENT_NO_BROWSER=1
EXPOSE 8080
VOLUME ["/config"]
ENTRYPOINT ["digent"]
CMD ["serve"]
