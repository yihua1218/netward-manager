FROM node:24-bookworm AS frontend
WORKDIR /app/frontend
COPY frontend/package*.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1-bookworm AS backend
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates openssh-client sqlite3 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=backend /app/target/release/netward /usr/local/bin/netward
COPY --from=frontend /app/frontend/dist ./frontend/dist
COPY inventory ./inventory
ENV DATABASE_URL=sqlite:data/netward.sqlite
EXPOSE 4173
CMD ["netward", "server", "--bind", "0.0.0.0:4173"]
