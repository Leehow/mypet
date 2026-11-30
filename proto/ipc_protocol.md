# Cyber-Pet Cross-Language IPC Protocol (`stem.sock`)

## Transport & Framing
- **Transport**: Unix Domain Socket (SOCK_STREAM) at `~/.pet/run/stem.sock` (override via `PET_STEM_SOCKET`).
- **Framing**: Length-prefixed UTF-8 JSON frames:
  - Bytes `0..4`: unsigned 32-bit big-endian payload length `N` (max 16 MiB).
  - Bytes `4..4+N`: UTF-8 JSON encoding of `IpcEnvelope`.
- **Resilience**: `pet-stem` (Ring 0) holds `~/.pet/run/stem.sock` permanently across `pet-kernel` blue-green hot-swaps so `macos-shell` never drops its socket connection.

## Envelope Structure
```json
{
  "id": "uuid-v4",
  "ts_unix_ms": 1764478800000,
  "message": { "type": "...", ... }
}
```

## Shell -> Stem -> Kernel Messages
| `type` | Payload Fields | Purpose |
| --- | --- | --- |
| `hello` | `client_name`, `version` | Handshake on connect; triggers immediate `ModulatorSnapshot` push |
| `organism_event` | `event: OrganismEvent` | Injects `UserPrompt`, `DesktopDigestChanged`, `ScheduleUpdated`, `ConsumableFed`, `UserPetted`, `CommandAction`, etc. |
| `sign_off_decision` | `request_id`, `approved`, `note` | User clicks Approve / Reject on anthropomorphic Sign-Off Slip |
| `window_snapshot_reply` | `request_id`, `mime_type`, `image_base64`, `redacted`, `error` | L2 ScreenCaptureKit reply to kernel's on-demand visual request |
| `cua_user_yield` | `reason` | Sent immediately when human moves physical mouse during Ghost Claw CUA |

## Kernel -> Stem -> Shell Messages
| `type` | Payload Fields | Purpose |
| --- | --- | --- |
| `modulator_snapshot` | `snapshot: ModulatorSnapshot` | 1Hz broadcast of blood-state hormones, stamina, phase, somatic tags, pose |
| `assistant_message` | `text`, `mood`, `somatic_tags`, `surf_url`, `tool_trace` | Spoken reply or spontaneous discovery bubble |
| `surfing_status` | `active`, `paused`, `current_url`, `page_title`, `summary` | Live status of the built-in silent Headless Browser |
| `sign_off_request` | `request_id`, `kind`, `title`, `summary`, `diff_preview`, `risk_level` | Triggers corner-docked Sign-Off Slip card |
| `request_window_snapshot` | `request_id`, `target_app`, `reason` | Triggers L2 ScreenCaptureKit capture (unless PrivacyFirewall redacts) |
| `ghost_cursor_command` | `visible`, `x`, `y`, `action_label`, `clicking` | Drives SwiftUI translucent Ghost Claw overlay |
| `evolution_status` | `case_id`, `stage`, `target_crate`, `message` | Live surgery/hot-swap/observation status notifications |
| `stem_notice` | `level`, `message` | Ring 0 brainstem status (hot-swap completed, rollback triggered) |

## Stem <-> Kernel Internal Control Protocol (`stem-kernel.sock`)
`pet-stem` manages `pet-kernel` lifecycle over a private Unix Domain Socket using the same 4-byte length-prefixed JSON framing:
- `StemToKernel`: `ForwardShellMessage`, `PrepareHandoff`, `RestoreHandoff(StateHandoffBundle)`, `HeartbeatPing`, `Shutdown`
- `KernelToStem`: `ForwardToShell`, `HandoffReady(StateHandoffBundle)`, `HeartbeatAck { rss_bytes, active_tasks }`, `EvolutionReady { case_id, next_binary_path, target_crate, trial_report_json }`
