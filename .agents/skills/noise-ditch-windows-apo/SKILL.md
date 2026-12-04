---
name: noise-ditch-windows-apo
description: Use when changing or reviewing Noise Ditch Windows APO COM code, endpoint registration, installer/uninstaller scripts, registry handling, or Windows audio integration.
---

# Noise Ditch Windows APO

- Read the touched code and relevant docs/SYSTEMDESIGN.md sections first. Treat scripts and registry changes as privileged, stateful operations.
- Preserve reversible installation: back up original endpoint state before mutation, scope registry writes narrowly, and make uninstall restore only state owned by this installer.
- Check COM/APO activation, resource lifetime, HRESULT/error paths, bitness, and Windows-specific cfg boundaries. Do not assume Windows audio behavior from non-Windows builds.
- Never run install/uninstall scripts or modify the host registry during verification unless explicitly requested. Prefer static review and compile checks; state what could not be validated on Windows audio hardware.
- Update operator documentation when install, rollback, prerequisites, or supported endpoints change. Avoid claims of compatibility without reproduced evidence.
- Keep work token-efficient: inspect targeted code and script sections, use focused diffs, and report only checks that actually ran.
