# Docker Image

The repository includes a Dockerfile for running Netward Manager as a single container.

## Local Build

```bash
docker build -t netward-manager .
```

## Run

```bash
docker run --rm -p 4173:4173 \
  -e PUBLIC_URL=http://127.0.0.1:4173 \
  -e ADMIN_EMAIL=admin@example.com \
  -v "$PWD/data:/app/data" \
  netward-manager
```

The container starts:

```bash
netward server --bind 0.0.0.0:4173
```

Persist `/app/data` to keep SQLite data.
