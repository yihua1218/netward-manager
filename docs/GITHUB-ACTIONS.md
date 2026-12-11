# GitHub Actions

The workflow in `.github/workflows/docker-image.yml` performs:

1. Frontend install and build.
2. Locked Rust build and synthetic tests, plus a socket-only PostgreSQL mirror and selective restore fixture.
3. Local Docker image build and loopback SPA/API smoke.
4. Docker image push to GitHub Container Registry on branch/tag pushes.

Pull requests build the Docker image without pushing it.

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
