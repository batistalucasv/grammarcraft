#!/usr/bin/env bash
set -euo pipefail

# Idempotent, user-scoped systemd --user installer for the GrammarCraft local
# HTTP proofreading daemon (`grammarcraft-cli api`). Requires no root privileges
# and enables Snap/Flatpak browsers to talk to GrammarCraft over loopback HTTP
# with a chmod 600 Bearer token and automatic ONNX specialist discovery.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_DIR="$CONFIG_HOME/grammarcraft"
TOKEN_FILE="$CONFIG_DIR/api-token"
SYSTEMD_USER_DIR="$CONFIG_HOME/systemd/user"
SERVICE_NAME="grammarcraft-api.service"
SERVICE_FILE="$SYSTEMD_USER_DIR/$SERVICE_NAME"
TEMPLATE_FILE="$SCRIPT_DIR/grammarcraft-api.service.in"
MODELS_DIR="$DATA_HOME/grammarcraft/models"

PORT="47891"
PORT_EXPLICIT=0
BIN_OVERRIDE=""
ROTATE_TOKEN=0
SHOW_TOKEN=0
DO_STATUS=0
DO_UNINSTALL=0
PURGE_TOKEN=0
DRY_RUN=0

usage() {
  cat <<'EOF'
Usage: install-daemon.sh [OPTIONS]

Installs, updates, checks, or removes the user-scoped GrammarCraft local HTTP
proofreading daemon (`grammarcraft-api.service`) via `systemd --user` (no root).

By default, binds to 127.0.0.1:47891 with a chmod 600 random Bearer token in
~/.config/grammarcraft/api-token and automatically discovers ONNX specialists
under ~/.local/share/grammarcraft/models/active-{pt-br,en-us}.

Options:
  --port <PORT>     Loopback TCP port in 1024..65535 (default: 47891)
  --bin <PATH>      Path to grammarcraft-cli binary (default: auto-detect)
  --rotate-token    Generate and save a fresh 32-byte hex Bearer token
  --show-token      Print the Bearer token value after install
  --status          Show systemd user service status and GET /v1/health check
  --uninstall       Stop, disable, and remove grammarcraft-api.service
  --purge-token     With --uninstall, also delete ~/.config/grammarcraft/api-token
  --dry-run         Show planned paths, rendered unit, and commands without changes
  -h, --help        Show this help
EOF
}

validate_port() {
  local raw="$1"
  if [[ ! "$raw" =~ ^[1-9][0-9]*$ ]] || (( raw < 1024 || raw > 65535 )); then
    echo "error: --port must be an integer between 1024 and 65535 (got '$raw')" >&2
    exit 2
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --port)
      if [[ $# -lt 2 ]]; then
        echo "error: --port requires a value" >&2
        exit 2
      fi
      PORT="$2"
      PORT_EXPLICIT=1
      shift 2
      ;;
    --port=*)
      PORT="${1#--port=}"
      PORT_EXPLICIT=1
      shift
      ;;
    --bin)
      if [[ $# -lt 2 ]]; then
        echo "error: --bin requires a path" >&2
        exit 2
      fi
      BIN_OVERRIDE="$2"
      shift 2
      ;;
    --bin=*)
      BIN_OVERRIDE="${1#--bin=}"
      shift
      ;;
    --rotate-token)
      ROTATE_TOKEN=1
      shift
      ;;
    --show-token)
      SHOW_TOKEN=1
      shift
      ;;
    --status)
      DO_STATUS=1
      shift
      ;;
    --uninstall)
      DO_UNINSTALL=1
      shift
      ;;
    --purge-token)
      PURGE_TOKEN=1
      shift
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
done

validate_port "$PORT"

if [[ "$DO_STATUS" -eq 1 && "$DO_UNINSTALL" -eq 1 ]]; then
  echo "error: cannot combine --status and --uninstall" >&2
  exit 2
fi
if [[ "$PURGE_TOKEN" -eq 1 && "$DO_UNINSTALL" -ne 1 ]]; then
  echo "error: --purge-token requires --uninstall" >&2
  exit 2
fi
if [[ "$DO_STATUS" -eq 1 && "$ROTATE_TOKEN" -eq 1 ]]; then
  echo "error: cannot combine --status and --rotate-token" >&2
  exit 2
fi
if [[ "$DO_UNINSTALL" -eq 1 && "$ROTATE_TOKEN" -eq 1 ]]; then
  echo "error: cannot combine --uninstall and --rotate-token" >&2
  exit 2
fi

abs_path_preserve_symlink() {
  local p="$1"
  if [[ "$p" == /* ]]; then
    printf '%s\n' "$p"
  else
    local dir base
    dir="$(dirname -- "$p")"
    base="$(basename -- "$p")"
    if [[ -d "$dir" ]]; then
      printf '%s/%s\n' "$(cd "$dir" && pwd)" "$base"
    else
      printf '%s/%s\n' "$(pwd)" "$p"
    fi
  fi
}

detect_binary() {
  if [[ -n "$BIN_OVERRIDE" ]]; then
    local resolved
    resolved="$(abs_path_preserve_symlink "$BIN_OVERRIDE")"
    if [[ ! -x "$resolved" ]]; then
      if [[ "$DRY_RUN" -eq 1 ]]; then
        echo "warning: --bin '$resolved' is not an executable file (continuing because --dry-run is set)" >&2
        printf '%s\n' "$resolved"
        return 0
      fi
      echo "error: --bin '$resolved' does not exist or is not executable" >&2
      exit 1
    fi
    printf '%s\n' "$resolved"
    return 0
  fi

  local candidate
  candidate="$HOME/.local/bin/grammarcraft-cli"
  if [[ -x "$candidate" ]]; then
    printf '%s\n' "$candidate"
    return 0
  fi

  if candidate="$(command -v grammarcraft-cli 2>/dev/null)"; then
    if [[ -x "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  fi

  candidate="$REPO_ROOT/target/release/grammarcraft-cli"
  if [[ -x "$candidate" ]]; then
    printf '%s\n' "$candidate"
    return 0
  fi

  if [[ "$DRY_RUN" -eq 1 ]]; then
    echo "warning: grammarcraft-cli not found; using placeholder '$HOME/.local/bin/grammarcraft-cli' for --dry-run" >&2
    printf '%s\n' "$HOME/.local/bin/grammarcraft-cli"
    return 0
  fi

  cat >&2 <<EOF
error: could not locate an executable 'grammarcraft-cli' binary.
Checked:
  1. $HOME/.local/bin/grammarcraft-cli
  2. PATH (command -v grammarcraft-cli)
  3. $REPO_ROOT/target/release/grammarcraft-cli

Build it with 'cargo build --release -p grammarcraft-cli' or pass '--bin <PATH>'.
EOF
  exit 1
}

format_systemd_arg() {
  local val="$1"
  if [[ "$val" == *$'\n'* || "$val" == *$'\r'* ]]; then
    echo "error: path cannot contain newline characters" >&2
    exit 1
  fi
  if [[ "$val" =~ [[:space:]\"\'\\\%] ]]; then
    local escaped="${val//\\/\\\\}"
    escaped="${escaped//\"/\\\"}"
    escaped="${escaped//%/%%}"
    printf '"%s"' "$escaped"
  else
    printf '%s' "$val"
  fi
}

escape_sed_repl() {
  printf '%s' "$1" | sed -e 's/[\\&|]/\\&/g'
}

read_template() {
  if [[ -f "$TEMPLATE_FILE" ]]; then
    cat "$TEMPLATE_FILE"
  else
    cat <<'EOF'
[Unit]
Description=GrammarCraft Local HTTP Proofreading Daemon
After=default.target

[Service]
Type=simple
ExecStart=@GRAMMARCRAFT_BIN@ api --listen @LISTEN_ADDR@ --token-file @TOKEN_FILE@
Restart=on-failure
RestartSec=3
NoNewPrivileges=true
UMask=0077
Environment=RUST_LOG=info

[Install]
WantedBy=default.target
EOF
  fi
}

render_unit() {
  local bin_path="$1"
  local listen_addr="$2"
  local token_path="$3"

  local fmt_bin fmt_token esc_bin esc_listen esc_token
  fmt_bin="$(format_systemd_arg "$bin_path")"
  fmt_token="$(format_systemd_arg "$token_path")"

  esc_bin="$(escape_sed_repl "$fmt_bin")"
  esc_listen="$(escape_sed_repl "$listen_addr")"
  esc_token="$(escape_sed_repl "$fmt_token")"

  read_template | sed \
    -e "s|@GRAMMARCRAFT_BIN@|${esc_bin}|g" \
    -e "s|@LISTEN_ADDR@|${esc_listen}|g" \
    -e "s|@TOKEN_FILE@|${esc_token}|g"
}

read_existing_token() {
  if [[ -f "$TOKEN_FILE" && -r "$TOKEN_FILE" ]]; then
    tr -d '\r\n' < "$TOKEN_FILE" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//'
  fi
}

generate_token() {
  local token=""
  if command -v openssl >/dev/null 2>&1; then
    token="$(openssl rand -hex 32)"
  elif command -v python3 >/dev/null 2>&1; then
    token="$(python3 -c 'import secrets; print(secrets.token_hex(32))')"
  elif command -v od >/dev/null 2>&1; then
    token="$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')"
  else
    echo "error: need openssl, python3, or od to generate a secure random Bearer token" >&2
    exit 1
  fi

  if [[ ! "$token" =~ ^[0-9a-fA-F]{64}$ ]]; then
    echo "error: generated Bearer token did not match expected 64-character hex format" >&2
    exit 1
  fi
  printf '%s\n' "$token"
}

write_token_file() {
  local token="$1"
  mkdir -p "$CONFIG_DIR"
  chmod 700 "$CONFIG_DIR"
  (
    umask 077
    local tmp
    tmp="$(mktemp "$CONFIG_DIR/.api-token.XXXXXX")"
    printf '%s\n' "$token" > "$tmp"
    chmod 600 "$tmp"
    mv -f "$tmp" "$TOKEN_FILE"
  )
}

describe_onnx_slot() {
  local slot="$1"
  local dir="$MODELS_DIR/$slot"
  if [[ -f "$dir/gector_meta.json" ]]; then
    printf 'found (%s)' "$dir"
  else
    printf 'not installed (%s)' "$dir"
  fi
}

fetch_health_json() {
  local port="$1"
  local token="$2"
  local escaped_tok="${token//\\/\\\\}"
  escaped_tok="${escaped_tok//\"/\\\"}"
  printf 'header = "Authorization: Bearer %s"\n' "$escaped_tok" \
    | curl -sf --max-time 2 -K - "http://127.0.0.1:${port}/v1/health"
}

print_health_summary() {
  local payload="$1"
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$payload" <<'PY'
import json
import sys

try:
    data = json.loads(sys.argv[1])
except Exception:
    print(sys.argv[1])
    sys.exit(0)

res = data.get("result") if isinstance(data, dict) else None
if not isinstance(res, dict):
    print(json.dumps(data))
    sys.exit(0)

specialists = res.get("onnx_specialists")
if isinstance(specialists, list) and specialists:
    spec_str = ", ".join(str(s) for s in specialists)
else:
    spec_str = "none"

print(f"  Status:           {res.get('status', 'unknown')}")
print(f"  Version:          {res.get('version', 'unknown')}")
print(f"  Model profile:    {res.get('model_profile', 'unknown')}")
print(f"  GECToR active:    {res.get('gector_active', False)} (quantized: {res.get('gector_quantized', False)})")
print(f"  ONNX specialists: {spec_str}")
PY
  elif command -v jq >/dev/null 2>&1; then
    printf '%s\n' "$payload" | jq -r '
      .result as $r |
      if $r then
        "  Status:           \($r.status // "unknown")\n" +
        "  Version:          \($r.version // "unknown")\n" +
        "  Model profile:    \($r.model_profile // "unknown")\n" +
        "  GECToR active:    \($r.gector_active // false) (quantized: \($r.gector_quantized // false))\n" +
        "  ONNX specialists: \(if ($r.onnx_specialists | type) == "array" and ($r.onnx_specialists | length) > 0 then ($r.onnx_specialists | join(", ")) else "none" end)"
      else
        . | tojson
      end
    '
  else
    printf '  Response: %s\n' "$payload"
  fi
}

detect_installed_port() {
  if [[ "$PORT_EXPLICIT" -eq 1 ]]; then
    printf '%s\n' "$PORT"
    return 0
  fi
  if [[ -f "$SERVICE_FILE" ]]; then
    local found
    found="$(sed -n 's/.*--listen[[:space:]]\+127\.0\.0\.1:\([0-9][0-9]*\).*/\1/p' "$SERVICE_FILE" | head -n 1)"
    if [[ -n "$found" ]]; then
      printf '%s\n' "$found"
      return 0
    fi
  fi
  printf '%s\n' "$PORT"
}

require_systemctl_user() {
  if ! command -v systemctl >/dev/null 2>&1; then
    echo "error: 'systemctl' not found; this installer requires systemd --user" >&2
    exit 1
  fi
}

if [[ "$DO_UNINSTALL" -eq 1 ]]; then
  if [[ "$DRY_RUN" -eq 1 ]]; then
    cat <<EOF
[dry-run] Planned uninstall actions:
  systemctl --user disable --now $SERVICE_NAME
  rm -f $SERVICE_FILE
  systemctl --user daemon-reload
  systemctl --user reset-failed $SERVICE_NAME
EOF
    if [[ "$PURGE_TOKEN" -eq 1 ]]; then
      echo "  rm -f $TOKEN_FILE"
    else
      echo "  (keep token file: $TOKEN_FILE; pass --purge-token to delete it)"
    fi
    exit 0
  fi

  require_systemctl_user
  systemctl --user disable --now "$SERVICE_NAME" 2>/dev/null || true
  rm -f "$SERVICE_FILE"
  systemctl --user daemon-reload
  systemctl --user reset-failed "$SERVICE_NAME" 2>/dev/null || true

  if [[ "$PURGE_TOKEN" -eq 1 ]]; then
    rm -f "$TOKEN_FILE"
    echo "Removed $SERVICE_NAME and purged Bearer token at $TOKEN_FILE."
  else
    echo "Removed $SERVICE_NAME (Bearer token preserved at $TOKEN_FILE; pass --purge-token to delete)."
  fi
  exit 0
fi

if [[ "$DO_STATUS" -eq 1 ]]; then
  require_systemctl_user
  EFFECTIVE_PORT="$(detect_installed_port)"
  echo "=== systemd --user status ($SERVICE_NAME) ==="
  systemctl --user status "$SERVICE_NAME" --no-pager || true
  echo
  echo "=== Local ONNX Specialist Auto-Discovery ==="
  echo "  active-pt-br: $(describe_onnx_slot active-pt-br)"
  echo "  active-en-us: $(describe_onnx_slot active-en-us)"
  echo
  echo "=== HTTP Health Check (GET http://127.0.0.1:${EFFECTIVE_PORT}/v1/health) ==="
  if ! command -v curl >/dev/null 2>&1; then
    echo "error: 'curl' is required to query /v1/health" >&2
    exit 1
  fi
  EXISTING_TOKEN="$(read_existing_token)"
  if [[ -z "$EXISTING_TOKEN" ]]; then
    echo "error: missing or empty Bearer token at $TOKEN_FILE" >&2
    exit 1
  fi
  if HEALTH_JSON="$(fetch_health_json "$EFFECTIVE_PORT" "$EXISTING_TOKEN")"; then
    print_health_summary "$HEALTH_JSON"
  else
    echo "error: daemon did not respond cleanly on http://127.0.0.1:${EFFECTIVE_PORT}/v1/health" >&2
    echo "Inspect logs with: journalctl --user -u $SERVICE_NAME -n 50 --no-pager" >&2
    exit 1
  fi
  exit 0
fi

BIN_PATH="$(detect_binary)"
LISTEN_ADDR="127.0.0.1:${PORT}"
UNIT_CONTENT="$(render_unit "$BIN_PATH" "$LISTEN_ADDR" "$TOKEN_FILE")"
EXISTING_TOKEN="$(read_existing_token)"

if [[ "$ROTATE_TOKEN" -eq 1 ]]; then
  TOKEN_ACTION="rotate (generate fresh 32-byte hex Bearer token, chmod 600)"
elif [[ -n "$EXISTING_TOKEN" ]]; then
  TOKEN_ACTION="reuse existing token (enforce chmod 700 dir / chmod 600 file)"
else
  TOKEN_ACTION="create new 32-byte hex Bearer token (chmod 600)"
fi

if [[ "$DRY_RUN" -eq 1 ]]; then
  cat <<EOF
[dry-run] GrammarCraft systemd --user daemon installation plan:
  Binary:          $BIN_PATH
  Listen address:  $LISTEN_ADDR
  Config dir:      $CONFIG_DIR (chmod 700)
  Token file:      $TOKEN_FILE (chmod 600)
  Token action:    $TOKEN_ACTION
  Service file:    $SERVICE_FILE (chmod 644)
  ONNX pt-BR slot: $(describe_onnx_slot active-pt-br)
  ONNX en-US slot: $(describe_onnx_slot active-en-us)

--- Rendered $SERVICE_NAME ---
$UNIT_CONTENT
--- End of unit ---

Planned commands:
  mkdir -p "$CONFIG_DIR" "$SYSTEMD_USER_DIR"
  chmod 700 "$CONFIG_DIR"
  # write/preserve "$TOKEN_FILE" (chmod 600)
  # write "$SERVICE_FILE" (chmod 644)
  systemctl --user daemon-reload
  systemctl --user enable --now $SERVICE_NAME   # (or restart if already active)
  curl -sf -H "Authorization: Bearer <token>" "http://${LISTEN_ADDR}/v1/health"
EOF
  exit 0
fi

require_systemctl_user

if [[ "$ROTATE_TOKEN" -eq 1 || -z "$EXISTING_TOKEN" ]]; then
  ACTIVE_TOKEN="$(generate_token)"
  write_token_file "$ACTIVE_TOKEN"
  TOKEN_STATE="generated"
  if [[ "$ROTATE_TOKEN" -eq 1 ]]; then
    TOKEN_STATE="rotated"
  fi
else
  mkdir -p "$CONFIG_DIR"
  chmod 700 "$CONFIG_DIR"
  chmod 600 "$TOKEN_FILE"
  ACTIVE_TOKEN="$EXISTING_TOKEN"
  TOKEN_STATE="reused"
fi

mkdir -p "$SYSTEMD_USER_DIR"
printf '%s\n' "$UNIT_CONTENT" > "$SERVICE_FILE"
chmod 644 "$SERVICE_FILE"

systemctl --user daemon-reload
if systemctl --user is-active --quiet "$SERVICE_NAME"; then
  systemctl --user enable "$SERVICE_NAME" >/dev/null
  systemctl --user restart "$SERVICE_NAME"
else
  systemctl --user enable --now "$SERVICE_NAME"
fi

HEALTH_JSON=""
if command -v curl >/dev/null 2>&1; then
  for _ in $(seq 1 20); do
    if HEALTH_JSON="$(fetch_health_json "$PORT" "$ACTIVE_TOKEN" 2>/dev/null)"; then
      break
    fi
    sleep 0.25
  done
fi

echo "Installed and started $SERVICE_NAME."
echo "  Binary:       $BIN_PATH"
echo "  Service file: $SERVICE_FILE"
echo "  Token file:   $TOKEN_FILE (chmod 600, $TOKEN_STATE)"
echo "  Daemon URL:   http://${LISTEN_ADDR}"
echo

if [[ -n "$HEALTH_JSON" ]]; then
  echo "Health check OK (GET http://${LISTEN_ADDR}/v1/health):"
  print_health_summary "$HEALTH_JSON"
else
  if command -v curl >/dev/null 2>&1; then
    echo "warning: daemon did not answer GET http://${LISTEN_ADDR}/v1/health within 5 seconds." >&2
    echo "Check logs with: journalctl --user -u $SERVICE_NAME -n 50 --no-pager" >&2
    exit 1
  else
    echo "Note: 'curl' not installed; skipped /v1/health verification."
  fi
fi

cat <<EOF

Browser Extension Setup (Snap/Flatpak Firefox & Chromium):
  1. Open the GrammarCraft browser extension popup -> Connection Settings.
  2. Set Local Daemon URL to: http://${LISTEN_ADDR}
  3. Copy your Bearer token from: $TOKEN_FILE
     Run: cat "$TOKEN_FILE"
EOF

if [[ "$SHOW_TOKEN" -eq 1 ]]; then
  echo "  Bearer token: $ACTIVE_TOKEN"
fi

cat <<EOF

ONNX Specialist Auto-Discovery:
  active-pt-br: $(describe_onnx_slot active-pt-br)
  active-en-us: $(describe_onnx_slot active-en-us)
EOF
