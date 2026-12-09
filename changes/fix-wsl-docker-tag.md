Fixed

- The Docker information tag now appears in WSL panes. The Windows app never read the Docker client configuration inside a WSL distribution, so the tag showed only when `DOCKER_CONTEXT` or `DOCKER_HOST` was exported. The existing bounded, killable guest helper now reads `~/.docker/config.json` (at most 1 MiB, no links, no daemon contact) and shows the selected context, or `docker` for the default. An exported `DOCKER_CONTEXT` or `DOCKER_HOST` keeps its precedence, a distribution without a Docker client shows no tag, and older helper requests and replies stay compatible.
