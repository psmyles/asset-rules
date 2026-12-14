# asset-rules

The shared Rust crate behind Asset Check, which checks art assets (textures, models) against a
technical artist's rules when they are committed to a Unity project.

Every checker depends on it: `fire-cli` (textures, in fire) and `review3d-cli` (models, in
3D Review), and Lookout, the app the rules are edited in, links it too. It answers one question
the same way for every caller (the commit hook, Fork, Lookout, CI): **how is this file checked?**
Its category, its type and why, its settings and its mode.

The formats are defined in Lookout's design documents (psmyles/lookout, `docs/`): the rules in
`FORMAT.md`, and the catalogs, matching and results in `CHECKERS.md`.

## What it is not

- **It is not the rules repository.** The rules are a separate git repository, a submodule of
  the project, which only the technical artist writes: `rules.json` and `categories/*.json`. This
  crate reads and writes them; it doesn't contain them.
- **It doesn't run checks.** It tells each checker which settings apply to a file, and the
  checker runs its checks. Each checker describes its rules in a catalog
  (`rules-catalog.toml`); this crate reads catalogs and checks rules against them, but the checks
  themselves are the checker's.

## What it holds

- `rules`: rules format 3. Reading, validating (with the checkers' catalogs), writing in the one
  house layout, matching (scope, category, type, settings, mode), and `rules explain`.
- `catalog`: catalog format 2, which each checker describes its categories and rules in;
  `codegen`, the code each checker's `build.rs` generates from its catalog.
- `results`: results version 2, which every checker writes; `cache`, which keeps each file's
  results until something that decides them changes; `git`, the staged files and their content.
- `json`: JSON that keeps its key order, in the house layout.

## Using it

The CLIs depend on a tagged release:

```toml
asset-rules = { git = "https://github.com/psmyles/asset-rules", tag = "v0.3.0" }
```

To build a CLI against unreleased changes, patch it from a `.cargo/config.toml` in the folder that
holds both checkouts. Not the CLI repository's own: fire and 3D Review both commit theirs, for the
static C runtime. Cargo merges the two, and one file serves both CLIs:

```toml
# <folder holding asset-rules, fire and 3d-review-rs>/.cargo/config.toml
[patch."https://github.com/psmyles/asset-rules"]
asset-rules = { path = "asset-rules" }
```

A path there is relative to the folder holding that `.cargo`. Remove the patch before committing a
CLI's `Cargo.lock`, which would otherwise record the local checkout.

## Developing

Pure Rust plus the `git` command. Builds on the latest stable Rust (1.88 at least). The gate:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The work plan is [`docs/PLAN.md`](docs/PLAN.md).

## Licence

MIT. See [`LICENSE`](LICENSE).
