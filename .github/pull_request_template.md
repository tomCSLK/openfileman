<!-- Thanks for contributing! Please read CONTRIBUTING.md first. -->

## What and why

## Checklist

- [ ] Every commit is signed off (`git commit -s`, see the DCO section in CONTRIBUTING.md)
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo deny --workspace check` pass
- [ ] No code from other file managers under an incompatible license
- [ ] `THIRD-PARTY-LICENSES.txt` regenerated if `Cargo.lock` changed (`python3 -I dev/third-party-licenses.py`)
- [ ] `README.md` and `CHANGELOG.md` updated where behaviour changed
- [ ] Use of AI tools, if any, is mentioned above
