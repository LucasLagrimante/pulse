#!/usr/bin/env bash
# ============================================================================
#  Limpeza segura do cache de build do Pulse (Windows NTFS via WSL ou nativo)
# ============================================================================
#
#  REGRAS DE SEGURANÇA (ver memory/build/cache-cargo-fora-do-temp.md):
#   - NUNCA apagar arquivos soltos por idade dentro de target/*/build ou deps/:
#     isso remove out/bindgen.rs do libsqlite3-sys mantendo libsqlite3.a e
#     quebra todos os builds seguintes.
#   - Toda remoção em target é ESTRUTURAL e ATÔMICA: pasta incremental/ inteira
#     ou perfil inteiro (debug/, release/, target-assistant/).
#   - Respeita o mesmo flock de build-native.sh e rust-check.sh para nunca
#     limpar enquanto uma compilação estiver em andamento.
#
#  USO:
#    npm run build:clean                 # --soft: órfãos + debug/incremental
#    npm run build:clean -- --dry-run    # apenas mostra uso e o que removeria
#    npm run build:clean -- --debug      # órfãos + apaga target/debug inteiro
#    npm run build:clean -- --full       # apaga target/, target-assistant/ e órfãos
#    npm run build:clean -- --auto       # poda automática (usada pelos scripts)
# ============================================================================

set -euo pipefail
cd "$(dirname "$0")/.."

MODE="soft"
DRY_RUN=0
FORCE_AUTO=0

for arg in "$@"; do
  case "$arg" in
    --soft) MODE="soft" ;;
    --debug) MODE="debug" ;;
    --full) MODE="full" ;;
    --auto) MODE="auto" ;;
    --dry-run) DRY_RUN=1 ;;
    --force) FORCE_AUTO=1 ;;
    -h|--help)
      sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "argumento desconhecido: $arg" >&2; exit 2 ;;
  esac
done

# Limites do modo --auto (em GB e dias)
AUTO_INTERVAL_DAYS="${PULSE_CACHE_PRUNE_DAYS:-7}"
MIN_FREE_GB="${PULSE_CACHE_MIN_FREE_GB:-20}"
MAX_INCREMENTAL_GB="${PULSE_CACHE_MAX_INCREMENTAL_GB:-2}"
MAX_DEBUG_GB="${PULSE_CACHE_MAX_DEBUG_GB:-15}"
MAX_RELEASE_GB="${PULSE_CACHE_MAX_RELEASE_GB:-12}"
MAX_ASSISTANT_GB="${PULSE_CACHE_MAX_ASSISTANT_GB:-5}"

CMD_EXE="/mnt/c/Windows/System32/cmd.exe"
IS_WSL_WIN=0
if [ "$(uname -s)" = "Linux" ] && [ -f "$CMD_EXE" ]; then
  IS_WSL_WIN=1
fi

# Adquire o lock compartilhado quando chamado diretamente (scripts que já
# detêm o lock exportam PULSE_BUILD_LOCK_HELD=1).
if [ "${PULSE_BUILD_LOCK_HELD:-0}" != "1" ]; then
  LOCK_FILE="${TMPDIR:-/tmp}/pulse-build-native.lock"
  [ "$IS_WSL_WIN" -eq 0 ] && LOCK_FILE="${TMPDIR:-/tmp}/pulse-build-linux.lock"
  exec 9>"$LOCK_FILE"
  if ! flock -n 9; then
    echo "[build:clean] outro build/rust-check está em andamento; aguarde terminar." >&2
    exit 1
  fi
fi

# ----------------------------------------------------------------------------
#  Modo Linux/macOS nativo (sem WSL interop): opera em src-tauri/target
# ----------------------------------------------------------------------------
if [ "$IS_WSL_WIN" -eq 0 ]; then
  TARGET_UNIX="$PWD/src-tauri/target"
  [ -d "$TARGET_UNIX" ] || { [ "$MODE" = "auto" ] || echo "[build:clean] $TARGET_UNIX não existe."; exit 0; }

  dir_gb_unix() {
    local p="$1"
    [ -e "$p" ] || { echo 0; return; }
    du -sb "$p" 2>/dev/null | awk '{printf "%.2f", $1/1073741824}'
  }

  remove_unix() {
    local p="$1" label="$2"
    [ -e "$p" ] || return 0
    local gb
    gb="$(dir_gb_unix "$p")"
    if [ "$DRY_RUN" -eq 1 ]; then
      echo "  [dry-run] removeria $label ($gb GB)"
    else
      echo "  removendo $label ($gb GB)…"
      rm -rf "$p"
    fi
  }

  case "$MODE" in
    soft)
      remove_unix "$TARGET_UNIX/debug/incremental" "target/debug/incremental"
      ;;
    debug)
      remove_unix "$TARGET_UNIX/debug" "target/debug"
      ;;
    full)
      remove_unix "$TARGET_UNIX" "src-tauri/target"
      ;;
    auto)
      STAMP="$TARGET_UNIX/.last-prune"
      NOW="$(date +%s)"
      LAST=0
      [ -f "$STAMP" ] && LAST="$(cat "$STAMP" 2>/dev/null || echo 0)"
      FREE_GB="$(df -BG "$TARGET_UNIX" | awk 'NR==2 {gsub(/G/,"",$4); print $4}')"
      AGE_DAYS=$(( (NOW - LAST) / 86400 ))
      if [ "$FORCE_AUTO" -eq 0 ] && [ "$AGE_DAYS" -lt "$AUTO_INTERVAL_DAYS" ] && [ "${FREE_GB:-999}" -ge "$MIN_FREE_GB" ]; then
        exit 0
      fi
      INC_GB="$(dir_gb_unix "$TARGET_UNIX/debug/incremental")"
      if awk "BEGIN {exit !($INC_GB > $MAX_INCREMENTAL_GB)}"; then
        remove_unix "$TARGET_UNIX/debug/incremental" "target/debug/incremental"
      fi
      DBG_GB="$(dir_gb_unix "$TARGET_UNIX/debug")"
      if awk "BEGIN {exit !($DBG_GB > $MAX_DEBUG_GB)}"; then
        remove_unix "$TARGET_UNIX/debug" "target/debug"
      fi
      [ "$DRY_RUN" -eq 0 ] && echo "$NOW" > "$STAMP"
      ;;
  esac
  exit 0
fi

# ----------------------------------------------------------------------------
#  Modo WSL -> Windows NTFS (%LOCALAPPDATA%\pulse-build ou PULSE_WIN_BUILD_DIR)
# ----------------------------------------------------------------------------
WIN_BUILD_WIN="${PULSE_WIN_BUILD_DIR:-$("$CMD_EXE" /c 'echo %LOCALAPPDATA%\pulse-build' < /dev/null 2>/dev/null | tr -d '\r')}"
if [ -z "$WIN_BUILD_WIN" ] || [[ "$WIN_BUILD_WIN" == *%* ]]; then
  echo "[build:clean] não foi possível resolver %LOCALAPPDATA%; defina PULSE_WIN_BUILD_DIR." >&2
  exit 1
fi

# Guarda contra caminhos perigosos (ex.: raiz de unidade C:\ ou D:\)
if [[ "$WIN_BUILD_WIN" =~ ^[A-Za-z]:\\?$ ]]; then
  echo "[build:clean] caminho de build inválido/perigoso: $WIN_BUILD_WIN" >&2
  exit 1
fi

WIN_BUILD_WSL="$(wslpath -u "$WIN_BUILD_WIN")"
if [ ! -d "$WIN_BUILD_WSL" ]; then
  [ "$MODE" = "auto" ] || echo "[build:clean] $WIN_BUILD_WIN não existe."
  exit 0
fi

# Espaço livre no drive Windows (instantâneo via df no ponto de montagem /mnt/<letra>)
DRIVE_LETTER="$(echo "${WIN_BUILD_WIN:0:1}" | tr '[:upper:]' '[:lower:]')"
FREE_GB="$(df -BG "/mnt/$DRIVE_LETTER" 2>/dev/null | awk 'NR==2 {gsub(/G/,"",$4); print $4}')"
FREE_GB="${FREE_GB:-999}"

STAMP_FILE="$WIN_BUILD_WSL/.last-prune"
NOW="$(date +%s)"

if [ "$MODE" = "auto" ] && [ "$FORCE_AUTO" -eq 0 ] && [ "$DRY_RUN" -eq 0 ]; then
  LAST=0
  [ -f "$STAMP_FILE" ] && LAST="$(cat "$STAMP_FILE" 2>/dev/null || echo 0)"
  AGE_DAYS=$(( (NOW - LAST) / 86400 ))
  if [ "$AGE_DAYS" -lt "$AUTO_INTERVAL_DAYS" ] && [ "$FREE_GB" -ge "$MIN_FREE_GB" ]; then
    exit 0
  fi
fi

# Mede tamanho em bytes via PowerShell nativo em NTFS (muito mais rápido que du via DrvFS)
win_size_bytes() {
  local win_path="$1"
  powershell.exe -NoProfile -InputFormat None -Command "
    \$p = '$win_path'
    if (-not (Test-Path -LiteralPath \$p)) { Write-Output 0; exit 0 }
    \$item = Get-Item -LiteralPath \$p -Force
    if (-not \$item.PSIsContainer) { Write-Output \$item.Length; exit 0 }
    \$sum = (Get-ChildItem -LiteralPath \$p -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
    if (\$null -eq \$sum) { Write-Output 0 } else { Write-Output ([long]\$sum) }
  " < /dev/null 2>/dev/null | tr -d '\r' | tail -n 1
}

fmt_gb() {
  awk -v b="${1:-0}" 'BEGIN {printf "%.2f", b / 1073741824}'
}

bytes_gt_gb() {
  awk -v b="${1:-0}" -v lim="$2" 'BEGIN {exit !(b > lim * 1073741824)}'
}

# Remoção nativa em NTFS via cmd.exe (ordens de grandeza mais rápida que rm -rf via DrvFS)
win_remove() {
  local win_path="$1" label="$2" bytes="$3"
  local gb
  gb="$(fmt_gb "$bytes")"
  if [ "$DRY_RUN" -eq 1 ]; then
    echo "  [dry-run] removeria $label ($gb GB)"
    FREED_BYTES=$((FREED_BYTES + bytes))
    return 0
  fi
  echo "  removendo $label ($gb GB)…"
  local wsl_path
  wsl_path="$(wslpath -u "$win_path")"
  if [ -d "$wsl_path" ]; then
    "$CMD_EXE" /c "rmdir /s /q \"$win_path\"" < /dev/null >/dev/null 2>&1 || rm -rf "$wsl_path"
  elif [ -e "$wsl_path" ]; then
    "$CMD_EXE" /c "del /f /q \"$win_path\"" < /dev/null >/dev/null 2>&1 || rm -f "$wsl_path"
  fi
  FREED_BYTES=$((FREED_BYTES + bytes))
}

# Remove qualquer item na raiz de pulse-build que não esteja na whitelist
clean_orphans() {
  local entry base win_entry bytes
  shopt -s nullglob dotglob
  for entry in "$WIN_BUILD_WSL"/*; do
    base="$(basename "$entry")"
    case "$base" in
      src|target|target-assistant|.last-prune) continue ;;
    esac
    win_entry="$WIN_BUILD_WIN\\$base"
    bytes="$(win_size_bytes "$win_entry")"
    win_remove "$win_entry" "órfão $base" "$bytes"
  done
  shopt -u nullglob dotglob
}

FREED_BYTES=0
echo "==> [build:clean] modo=$MODE | dir=$WIN_BUILD_WIN | livre em ${DRIVE_LETTER^^}:=${FREE_GB} GB"

case "$MODE" in
  soft)
    clean_orphans
    for sub in "target\\debug\\incremental" "target-assistant\\debug\\incremental"; do
      if [ -d "$WIN_BUILD_WSL/$(echo "$sub" | tr '\\' '/')" ]; then
        b="$(win_size_bytes "$WIN_BUILD_WIN\\$sub")"
        win_remove "$WIN_BUILD_WIN\\$sub" "$sub" "$b"
      fi
    done
    ;;
  debug)
    clean_orphans
    for sub in "target\\debug" "target-assistant\\debug"; do
      if [ -d "$WIN_BUILD_WSL/$(echo "$sub" | tr '\\' '/')" ]; then
        b="$(win_size_bytes "$WIN_BUILD_WIN\\$sub")"
        win_remove "$WIN_BUILD_WIN\\$sub" "$sub" "$b"
      fi
    done
    ;;
  full)
    clean_orphans
    for sub in "target" "target-assistant"; do
      if [ -d "$WIN_BUILD_WSL/$sub" ]; then
        b="$(win_size_bytes "$WIN_BUILD_WIN\\$sub")"
        win_remove "$WIN_BUILD_WIN\\$sub" "$sub" "$b"
      fi
    done
    ;;
  auto)
    clean_orphans

    # 1. target\debug: verifica tamanho total primeiro; se estourar o teto,
    #    remove o perfil debug inteiro de forma atômica (já inclui incremental).
    if [ -d "$WIN_BUILD_WSL/target/debug" ]; then
      DBG_BYTES="$(win_size_bytes "$WIN_BUILD_WIN\\target\\debug")"
      if bytes_gt_gb "$DBG_BYTES" "$MAX_DEBUG_GB"; then
        win_remove "$WIN_BUILD_WIN\\target\\debug" "target\\debug (acima do teto de ${MAX_DEBUG_GB} GB)" "$DBG_BYTES"
      elif [ -d "$WIN_BUILD_WSL/target/debug/incremental" ]; then
        INC_BYTES="$(win_size_bytes "$WIN_BUILD_WIN\\target\\debug\\incremental")"
        if bytes_gt_gb "$INC_BYTES" "$MAX_INCREMENTAL_GB" || [ "$FREE_GB" -lt "$MIN_FREE_GB" ]; then
          win_remove "$WIN_BUILD_WIN\\target\\debug\\incremental" "target\\debug\\incremental (teto ${MAX_INCREMENTAL_GB} GB)" "$INC_BYTES"
        fi
      fi
    fi

    # 2. target\release: remove perfil inteiro só se estourar o teto
    if [ -d "$WIN_BUILD_WSL/target/release" ]; then
      REL_BYTES="$(win_size_bytes "$WIN_BUILD_WIN\\target\\release")"
      if bytes_gt_gb "$REL_BYTES" "$MAX_RELEASE_GB"; then
        win_remove "$WIN_BUILD_WIN\\target\\release" "target\\release (acima do teto de ${MAX_RELEASE_GB} GB)" "$REL_BYTES"
      fi
    fi

    # 3. target-assistant: remove inteiro só se estourar o teto
    if [ -d "$WIN_BUILD_WSL/target-assistant" ]; then
      AST_BYTES="$(win_size_bytes "$WIN_BUILD_WIN\\target-assistant")"
      if bytes_gt_gb "$AST_BYTES" "$MAX_ASSISTANT_GB"; then
        win_remove "$WIN_BUILD_WIN\\target-assistant" "target-assistant (acima do teto de ${MAX_ASSISTANT_GB} GB)" "$AST_BYTES"
      fi
    fi
    ;;
esac

if [ "$DRY_RUN" -eq 0 ]; then
  echo "$NOW" > "$STAMP_FILE"
  FREE_AFTER="$(df -BG "/mnt/$DRIVE_LETTER" 2>/dev/null | awk 'NR==2 {gsub(/G/,"",$4); print $4}')"
  echo "==> [build:clean] liberado: $(fmt_gb "$FREED_BYTES") GB | livre em ${DRIVE_LETTER^^}:=${FREE_AFTER:-?} GB"
else
  echo "==> [build:clean] [dry-run] liberaria: $(fmt_gb "$FREED_BYTES") GB"
fi
