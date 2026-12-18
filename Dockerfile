# The source offer contains only build inputs, never runtime data or secrets.
FROM zricethezav/gitleaks:v8.30.1@sha256:c00b6bd0aeb3071cbcb79009cb16a60dd9e0a7c60e2be9ab65d25e6bc8abbb7f AS source
WORKDIR /source
COPY Cargo.toml Cargo.lock LICENSE README.md Dockerfile BRANDS.md build.rs .dockerignore ./
COPY templates/ templates/
COPY src/ src/
COPY migrations/ migrations/
COPY assets/ assets/
COPY vendor/ vendor/
COPY i18n/ i18n/
RUN --network=none gitleaks dir --redact --no-banner /source && tar -czf /calrs-source.tar.gz .

# Stage 1: Build
FROM rust:slim-trixie AS builder

WORKDIR /build

# Pre-build dependencies (cached unless Cargo.toml/Cargo.lock change)
COPY Cargo.toml Cargo.lock ./
COPY vendor/ vendor/
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release --locked && rm -rf src

# Build the real binary
COPY build.rs ./
COPY src/ src/
COPY migrations/ migrations/
COPY assets/ assets/
COPY i18n/ i18n/
RUN touch src/main.rs && cargo build --release --locked

# Stage 2: Runtime
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

RUN useradd -r -s /bin/false -m -d /var/lib/calrs calrs

COPY --from=builder /build/target/release/calrs /usr/local/bin/calrs
COPY --from=source /source/templates/ /opt/calrs/templates/
COPY --from=source /calrs-source.tar.gz /opt/calrs/calrs-source.tar.gz

WORKDIR /opt/calrs
USER calrs

ENV CALRS_DATA_DIR=/var/lib/calrs
EXPOSE 3000

ENTRYPOINT ["calrs"]
CMD ["serve", "--host", "0.0.0.0", "--port", "3000"]
