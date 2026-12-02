# Agent Recipe: `legends-hyperyap`

Deterministic operator procedure for `legends-hyperyap` (`v0.2.0`). This recipe is loaded via the `cto-legends` router (`cto-legends handoff legends-hyperyap`). Do not register `legends-hyperyap` as a standalone skill.

## Readiness Check

Verify the source build environment, unit test suite, and release hygiene gate before building or controlling HyperYap:

```bash
python scripts/check_release.py
cargo build --release --manifest-path hotkeys/Cargo.toml
cargo test --manifest-path hotkeys/Cargo.toml
pnpm test
pnpm run lint
pnpm run build
```

Note: On Windows, build `hotkeys/Cargo.toml` in release mode before running `cargo test --manifest-path src-tauri/Cargo.toml` because `src-tauri/tauri.conf.json` bundles `../hotkeys/target/release/hyperyap-hotkeys.exe`.

## Machine-Readable Route Catalog

See [`routes.json`](../routes.json) at the repository root for the full catalog of:

- All registered Tauri IPC commands (`src-tauri/src/lib.rs`) with `$0` local-inference vs optional remote-LLM tags.
- The opt-in loopback HTTP transcription API (`POST http://127.0.0.1:4800/api/transcribe`, documented in [`docs/API_USAGE.md`](API_USAGE.md)).
- The CLI import surface and shared ASR allowlist metadata.

## Build, CLI & Local API Command Reference

| Command / Surface | Purpose | Key Options / Endpoints |
| --- | --- | --- |
| `bash .github/scripts/download-parakeet-model.sh resources` | Fetch and SHA-256 verify the pinned Parakeet TDT 0.6B v2 INT8 ONNX model (`d64884b484b919e9656d0b70cb95dfdc98852bef`) | Destination directory (`resources`) |
| `cargo build --release --manifest-path hotkeys/Cargo.toml` | Compile the opt-in native Windows Rust hotkey and smart terminal paste helper (`hyperyap-hotkeys.exe`) | `--release` |
| `pnpm test` | Run frontend unit tests (`node --test`) and `cargo test --manifest-path src-tauri/Cargo.toml` | Also `pnpm run test:frontend`, `pnpm run test:rust` |
| `pnpm tauri dev` | Run HyperYap in development mode (Vite + Rust Tauri shell) | None |
| `pnpm tauri build` | Build production desktop application and installer bundle | `--no-bundle` |
| `hyperyap import <FILE> [-s\|--strategy replace\|merge]` | Import a `.hyperyap` JSON configuration file from the CLI (`<= 2 MiB`, symlinks refused) | `<FILE>`, `-s replace` (default) or `-s merge` |
| `POST http://127.0.0.1:<port>/api/transcribe` | Optional localhost HTTP transcription API when enabled in Settings (see [`docs/API_USAGE.md`](API_USAGE.md)) | Requires `Authorization: Bearer <api_token>` header and multipart `audio=@file.wav` |

## Parakeet v2/v3 Compatibility & Shared ASR Allowlist

Core transcription runs 100% locally (`$0` local inference) via ONNX Runtime (`src-tauri/src/engine/engine.rs`) with CUDA 12 GPU acceleration on Windows x64 and automatic CPU fallback. Optional remote LLM post-processing is disabled by default and sends submitted text to the user-configured endpoint when explicitly enabled.

### Shared ASR Allowlist Parity with `legends-ambient-intelligence`

Both `legends-hyperyap` (live push-to-talk dictation via ONNX INT8) and `legends-ambient-intelligence` (passive batch/USB audio ingestion via NeMo CUDA or Whisper) share an explicit ASR model allowlist to prevent untrusted model path execution:

| HyperYap Model ID (`src-tauri/src/model/model.rs`) | `legends-ambient-intelligence` Equivalent | Language Scope | Status in HyperYap |
| --- | --- | --- | --- |
| `parakeet-tdt-0.6b-v2-smcleod-int8` | `nvidia/parakeet-tdt-0.6b-v2` | English-focused (default) | Bundled / SHA-256 pinned (`d64884b484b919e9656d0b70cb95dfdc98852bef`) |
| `parakeet-tdt-0.6b-v3-int8` | `nvidia/parakeet-tdt-0.6b-v3` | Multilingual (optional) | Supported ONNX INT8 layout when user-supplied under `resources/parakeet-tdt-0.6b-v3-int8/` |
| `parakeet-unified-en-0.6b-smoothquant-pilot-int8` | None (HyperYap ONNX pilot) | English-focused (optional) | Supported ONNX INT8 layout when user-supplied |

### Model Validation & Compatibility Notes

- **Required ONNX INT8 files**: Every local model directory must contain non-symlink regular files `encoder-model.int8.onnx`, `decoder_joint-model.int8.onnx`, `nemo128.onnx`, and `vocab.txt` (`src-tauri/src/model/model.rs`). Symlinks, path traversal (`..`, `/`, `\`), tiny stubs (`< 64` bytes), and HTML CDN error pages are rejected.
- **Parakeet v2 vs v3 decoding**: `ParakeetModel::load_vocab` parses indexed SentencePiece `vocab.txt` (`<token> <id>` with `<blk>`) as well as plain ordered `vocab.txt`, and `ParakeetModel::decode_sequence` slices TDT vocabulary logits dynamically against `self.vocab_size`, allowing both Parakeet TDT 0.6B v2 (default English) and user-supplied Parakeet TDT 0.6B v3 INT8 ONNX exports to run without code changes.
- **No silent cloud fallback**: If a selected optional model (such as `parakeet-tdt-0.6b-v3-int8`) is missing or incomplete on disk, HyperYap falls back strictly to the local pinned `parakeet-tdt-0.6b-v2-smcleod-int8` directory and never sends audio to a remote API.

## Environment Variables

| Variable | Purpose | Default |
| --- | --- | --- |
| `HYPERYAP_ASR_MODEL_ID` | Override the speech model directory name under `resources/` (must match a valid local model folder) | `parakeet-tdt-0.6b-v2-smcleod-int8` |
| `HYPERYAP_ASR_MODEL_DIR` | Override the full filesystem path to a validated ONNX Parakeet model directory | None (uses bundled or `%APPDATA%` resources path) |

## EDR and Security Guardrails

- **No script wrappers**: Do not generate or execute `.ps1`, `.bat`, `.cmd`, `.vbs`, or `.ahk` files.
- **No hidden window flags**: Never pass hidden window or execution-policy bypass flags when spawning processes.
- **No persistence mutation without consent**: Autostart (`autostart`) and the Windows workstation hotkey helper (`enable_hotkeys_helper`) are disabled (`false`) by default and require explicit user opt-in.
- **Event-driven shortcuts**: Windows shortcuts use OS-registered `RegisterHotKey` + `WM_HOTKEY` message delivery by default (unconditional key-state polling is prohibited).
- **Explicit argv execution**: Always invoke `pnpm`, `cargo`, and native binaries with explicit argument arrays (`shell=False`).
