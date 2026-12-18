set positional-arguments
set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --justfile workflow.just --list

# Run a recipe from the project's Justfile in its development shell.
task recipe *args:
    @case "$1" in ci-desktop) shell=desktop ;; *) shell=default ;; esac; \
      exec nix develop ".#$shell" --command just --justfile Justfile -- "$@"

build: (task "build")

ci: (task "ci")

ci-desktop: (task "ci-desktop")

verify-pins: (task "verify-pins")
