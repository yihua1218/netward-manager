# GitHub Actions

The workflow in `.github/workflows/docker-image.yml` performs:

1. Frontend install and build.
2. Locked Rust build and synthetic tests, plus a socket-only PostgreSQL mirror and selective restore fixture.
3. Local Docker image build and loopback SPA/API smoke.
4. Docker image push to GitHub Container Registry on pushes to main, master or matching version tags.

Pull requests, manual runs and pushes to yihua1218/netward-remediation build and test the image without logging into the registry or publishing it.

There is intentionally no staging deployment step yet.

## Image Tags

The workflow uses Docker metadata tags, including:

- branch tags
- pull request tags
- semantic version tags
- SHA tags
- `latest` for the default branch

The image name is:

```text
ghcr.io/<owner>/<repository>
```
