---
name: noise-ditch-windows-release
description: Verify Noise Ditch Windows build artifacts and prepare a release handoff.
disable-model-invocation: true
---

# Windows release checks

- Read the build section of README.md and the handoff section of docs/DELIVERABLES.md. Record the source revision, local changes, and Rust target.
- When checking a release, run `cargo test --workspace` and `cargo build --release --workspace`. Confirm the fresh Windows EXE and APO DLL in the release output directory. Record their sizes and any build warnings.
- Report tray + VB-Cable and Windows APO separately. For live checks, record the Windows version, headset, and results. Check current APO limitations against available evidence.
- Review setup and rollback together in scripts/install-apo.ps1 and scripts/uninstall-apo.ps1. Run them only when the user requests a live install or uninstall.
- Summarize artifacts, checks, and outstanding hardware verification in a few lines.
