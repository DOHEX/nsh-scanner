# Releasing

Releases are made by [release-plz](https://release-plz.dev) in GitHub Actions
(`.github/workflows/release-plz.yml`, configured in `release-plz.toml`), and
published to crates.io with
[Trusted Publishing](https://crates.io/docs/trusted-publishing): no registry
token is stored anywhere.

## A release

1. Each change that a user would notice adds its entry to `CHANGELOG.md`,
   under `## [Unreleased]`, in the change's own PR.
2. On each push to `main` with a commit a user may notice (`feat`, `fix`,
   `perf`, `revert` or a breaking `type!:`; `release_commits` in
   `release-plz.toml`), release-plz opens or updates a PR named
   `chore(nsh-scanner): release v…`. It sets the version in `Cargo.toml` and
   `Cargo.lock`, and adds `## [x.y.z] - date` below `## [Unreleased]`, so the
   entries written there become that version's notes. The version comes from
   the commits since the last release (`fix:` and `feat:` a patch before 1.0,
   `!` or `BREAKING CHANGE` a minor) and from `cargo-semver-checks`, which
   compares the public API with the version on crates.io and raises the bump
   to a minor if it breaks.
3. Check the PR: the version, and that the notes are complete. To release a
   different version (a minor for new features, say), set it in `Cargo.toml`
   and `Cargo.lock` on `main`, in a PR of its own: release-plz keeps a version
   that is not on crates.io yet.
4. Merge it. release-plz then runs `cargo publish`, pushes the tag `vx.y.z` and
   creates the GitHub release, whose text is the version's CHANGELOG section.

A version on crates.io cannot be deleted, only yanked (`cargo yank`), so the
merge of the release PR is the decision to release.

The release PR is opened with the workflow's `GITHUB_TOKEN`, and GitHub runs no
workflows for PRs opened that way: CI does not run on it. The release PR changes
only the version and the changelog, and `cargo publish` builds the crate before
uploading it; CI's run on `main`, for the commits it releases, is the check to
look at before merging.

## What the crate contains

`include` in `Cargo.toml` lists the Rust sources, `nsh.json`, README, CHANGELOG
and LICENSE. NSH picks up the Android manifest and platform camera backends
from `nsh-camera-kit` ([ADR 0023](adr/0023-camera-capture-via-nsh-camera-kit.md)).
CI runs `cargo package --locked` to build the packaged crate. Use
`cargo package --list` to inspect its contents.

## Set up once

These are done by an owner of the crate, by hand.

1. **The first version was published with a token.** Trusted Publishing is
   set on a crate that exists, so 0.1.0 was published by a workflow run by
   hand, `.github/workflows/publish-first.yml` (in the history of #7), with a
   crates.io token in the secret `CARGO_REGISTRY_TOKEN`. crates.io publishes
   only for an account with a verified email address.
2. **The trusted publisher on crates.io.** The crate's page → Settings →
   Trusted Publishing → Add: GitHub, owner `DOHEX`, repository `nsh-scanner`,
   workflow `release-plz.yml`, environment left empty. Then, optionally, turn on
   “Trusted Publishing only”, which refuses uploads with API tokens.
3. **Actions may open PRs.** The repository's Settings → Actions → General →
   Workflow permissions: allow “Allow GitHub Actions to create and approve
   pull requests”. Without it, the release PR job fails.
4. **No token is left.** Delete the repository secret `CARGO_REGISTRY_TOKEN`,
   and revoke its token on crates.io (Account Settings → API Tokens).
