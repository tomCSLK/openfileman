# Contributing to openfileman

Thanks for your interest! Testing openfileman on your machine and telling us what breaks is a valuable contribution.

## Reporting bugs and ideas

- **Bugs:** open an issue with the bug report form. Please leave private file names, server names and addresses out of texts
  and screenshots.
- **Ideas:** use the feature request form.
- **Security vulnerabilities:** please do **not** open a public issue, see [`SECURITY.md`](SECURITY.md).

For a larger change, open an issue first so we can agree on the approach before you invest the time. The user interface follows
a fixed design (`docs/entwurf/ui/`, in German); changes to it need an agreement first.

## Development

Requirements and building are described in the [README](README.md#installation). Before you open a pull request, all of these
must pass; CI runs the same checks:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny --workspace check          # cargo install cargo-deny --locked
python3 -I dev/third-party-licenses.py --check
```

Please do not run `cargo fmt` over existing files: the code is not formatted with rustfmt's defaults, and the change would hide
the real one.

Never test emptying the trash outside a sandbox or a separate user account: it empties your real trash.

## Conventions

- **Language:** code comments, the planning files and the user interface are German at the moment; README, changelog and this
  guide are English. Issues and pull requests are welcome in both languages.
- **`crates/dm-core` stays free of GTK**, so that it can be tested without a window. Nothing in the window may block: reading,
  copying and network access run in the background.
- **No code from other file managers** under an incompatible license (for example GPL or AGPL); ideas and behaviour are fine.
- **Dependencies:** only maintained crates under a permissive license (see `deny.toml`). After any change to `Cargo.lock`, run
  `python3 -I dev/third-party-licenses.py` and commit `THIRD-PARTY-LICENSES.txt`.
- **No third-party assets** (images, sounds, fonts) without a clear license that allows redistribution.

## Use of AI tools

Large parts of openfileman were written with the help of an AI assistant (Claude). If you use AI tools for a contribution, say so
in the pull request, review the result yourself and make sure you can explain every change.

## Developer Certificate of Origin (DCO)

openfileman uses the [Developer Certificate of Origin 1.1](https://developercertificate.org/) instead of a contributor license
agreement. By signing off a commit you certify that you wrote the change, or otherwise have the right to submit it under the
project's license. `git commit -s` adds the line for you:

```
Signed-off-by: Jane Doe <jane@example.org>
```

## License

openfileman is licensed under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option. Unless
you explicitly state otherwise, any contribution you submit is licensed the same way, without any additional terms or conditions.
