# Build layer
FROM rust:1.87 as builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY src ./src

RUN cargo build --release --no-default-features --features with_openssl

# Runtime layer
FROM debian:bookworm-slim
WORKDIR /app

COPY --from=builder /app/target/release/simple_cex /usr/local/bin/app

EXPOSE 3030

ENTRYPOINT ["/usr/local/bin/app"]