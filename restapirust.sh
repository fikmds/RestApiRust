#!/usr/bin/env bash
# Wrapper operasional RestApiRust: build, start/stop, status, logs, test, dev.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

RUN_DIR="$ROOT_DIR/.run"
PID_FILE="$RUN_DIR/restapirust.pid"
LOG_FILE="$RUN_DIR/restapirust.log"
DEV_LOG="$RUN_DIR/restapirust-dev-backend.log"
BIN="$ROOT_DIR/target/release/rust-axum-rest-api"
FRONTEND_DIR="$ROOT_DIR/frontend"
DIST_INDEX="$FRONTEND_DIR/dist/index.html"

load_env_file() {
  local file="${1:-}"
  if [ -n "$file" ] && [ -f "$file" ]; then
    set -a
    # shellcheck disable=SC1090
    . "$file"
    set +a
  fi
}

if [ -n "${ENV_FILE:-}" ]; then
  load_env_file "$ENV_FILE"
elif [ -f "$ROOT_DIR/.env" ]; then
  load_env_file "$ROOT_DIR/.env"
fi

HOST="${HOST:-127.0.0.1}"
PORT="${PORT:-3000}"
DEV_HOST="${DEV_HOST:-127.0.0.1}"

case "$HOST" in
  0.0.0.0) CHECK_HOST="127.0.0.1" ;;
  "[::]" | "::") CHECK_HOST="[::1]" ;;
  localhost) CHECK_HOST="127.0.0.1" ;;
  *) CHECK_HOST="$HOST" ;;
esac
BASE_URL="http://${CHECK_HOST}:${PORT}"
DISPLAY_URL="http://${HOST}:${PORT}"

log() { printf '%s\n' "$*"; }
err() { printf 'ERROR: %s\n' "$*" >&2; }

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || {
    err "perintah '$1' tidak ditemukan"
    exit 1
  }
}

http_get() {
  local url="$1"
  if command -v curl >/dev/null 2>&1; then
    curl -fsS --max-time 2 "$url" 2>/dev/null
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- --timeout=2 "$url" 2>/dev/null
  else
    return 1
  fi
}

health_ok() {
  http_get "$BASE_URL/api/health" >/dev/null
}

is_running() {
  [ -f "$PID_FILE" ] || return 1
  local pid
  pid="$(cat "$PID_FILE" 2>/dev/null || true)"
  [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null
}

wait_ready() {
  local pid="$1" timeout="${2:-30}" elapsed=0
  while [ "$elapsed" -lt $((timeout * 2)) ]; do
    if ! kill -0 "$pid" 2>/dev/null; then
      return 1
    fi
    if health_ok; then
      return 0
    fi
    sleep 0.5
    elapsed=$((elapsed + 1))
  done
  return 1
}

ensure_node_deps() {
  need_cmd npm
  if [ ! -d "$FRONTEND_DIR/node_modules" ]; then
    log "Memasang dependensi frontend (npm ci)..."
    (cd "$FRONTEND_DIR" && npm ci)
  fi
}

build_frontend() {
  ensure_node_deps
  log "Build frontend..."
  (cd "$FRONTEND_DIR" && npm run build)
}

build_backend() {
  need_cmd cargo
  log "Build backend (release)..."
  cargo build --release
}

ensure_artifacts() {
  need_cmd cargo
  if [ ! -x "$BIN" ]; then
    build_backend
  fi
  if [ ! -f "$DIST_INDEX" ]; then
    build_frontend
  fi
}

cmd_build() {
  local target="${1:-all}"
  case "$target" in
    all | "")
      build_frontend
      build_backend
      ;;
    frontend) build_frontend ;;
    backend) build_backend ;;
    *)
      err "target build tidak dikenal: $target (pakai: all|frontend|backend)"
      exit 2
      ;;
  esac
  log "Build selesai."
}

cmd_start() {
  mkdir -p "$RUN_DIR"
  if is_running; then
    log "RestApiRust sudah berjalan (pid $(cat "$PID_FILE")) di $DISPLAY_URL"
    return 0
  fi
  rm -f "$PID_FILE"
  ensure_artifacts
  if health_ok; then
    err "Port $PORT sudah dipakai proses lain yang membalas /api/health. Set PORT lain atau hentikan proses itu."
    exit 1
  fi

  log "Menjalankan RestApiRust di $DISPLAY_URL ..."
  nohup "$BIN" >>"$LOG_FILE" 2>&1 &
  local pid=$!
  echo "$pid" >"$PID_FILE"

  if wait_ready "$pid" 30; then
    log "Siap. PID $pid | dashboard: $DISPLAY_URL | API: $DISPLAY_URL/api"
    log "Log: $LOG_FILE"
  else
    err "Server gagal siap dalam 30 detik."
    tail -n 30 "$LOG_FILE" >&2 || true
    if kill -0 "$pid" 2>/dev/null; then kill "$pid" 2>/dev/null || true; fi
    rm -f "$PID_FILE"
    exit 1
  fi
}

cmd_stop() {
  if [ ! -f "$PID_FILE" ]; then
    log "RestApiRust tidak sedang berjalan (tidak ada PID file)."
    return 0
  fi
  local pid
  pid="$(cat "$PID_FILE" 2>/dev/null || true)"
  if [ -z "$pid" ] || ! kill -0 "$pid" 2>/dev/null; then
    rm -f "$PID_FILE"
    log "RestApiRust tidak sedang berjalan (PID file basi dihapus)."
    return 0
  fi

  log "Menghentikan RestApiRust (pid $pid)..."
  kill "$pid" 2>/dev/null || true
  local i=0
  while [ "$i" -lt 50 ]; do
    if ! kill -0 "$pid" 2>/dev/null; then
      break
    fi
    sleep 0.2
    i=$((i + 1))
  done
  if kill -0 "$pid" 2>/dev/null; then
    log "Proses belum berhenti, mengirim SIGKILL..."
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -f "$PID_FILE"
  log "Berhenti."
}

cmd_restart() {
  cmd_stop
  cmd_start
}

cmd_status() {
  if is_running; then
    local pid
    pid="$(cat "$PID_FILE")"
    log "● running (pid $pid)"
    log "  Dashboard : $DISPLAY_URL"
    log "  API info  : $DISPLAY_URL/api"
    log "  Log       : $LOG_FILE"
    if health_ok; then
      log "  Health    : $(http_get "$BASE_URL/api/health")"
    else
      log "  Health    : belum merespons /api/health"
    fi
  else
    log "○ stopped"
  fi
}

cmd_logs() {
  if [ ! -f "$LOG_FILE" ]; then
    log "Belum ada log di $LOG_FILE"
    return 0
  fi
  if [ "${1:-}" = "-f" ] || [ "${1:-}" = "--follow" ]; then
    tail -n "${LINES:-100}" -f "$LOG_FILE"
  else
    tail -n "${LINES:-100}" "$LOG_FILE"
  fi
}

cmd_health() {
  http_get "$BASE_URL/api/health" || {
    err "Health check gagal di $BASE_URL/api/health"
    exit 1
  }
  printf '\n'
}

cmd_run() {
  ensure_artifacts
  log "Menjalankan RestApiRust foreground di $DISPLAY_URL (Ctrl+C untuk berhenti)..."
  exec "$BIN"
}

cmd_dev() {
  need_cmd cargo
  mkdir -p "$RUN_DIR"
  if is_running; then
    err "Service produksi sedang berjalan. Jalankan './restapirust.sh stop' dulu sebelum mode dev."
    exit 1
  fi
  ensure_node_deps

  log "Menjalankan backend dev (cargo run) di port $PORT..."
  cargo run >"$DEV_LOG" 2>&1 &
  local backend_pid=$!
  trap 'kill "$backend_pid" 2>/dev/null || true' EXIT INT TERM

  local elapsed=0
  while [ "$elapsed" -lt 60 ]; do
    if ! kill -0 "$backend_pid" 2>/dev/null; then
      err "Backend dev berhenti lebih awal. Log:"
      tail -n 30 "$DEV_LOG" >&2 || true
      exit 1
    fi
    if health_ok; then break; fi
    sleep 0.5
    elapsed=$((elapsed + 1))
  done
  if ! health_ok; then
    err "Backend dev tidak siap dalam 30 detik. Log:"
    tail -n 30 "$DEV_LOG" >&2 || true
    exit 1
  fi

  log "Backend siap. Log backend: $DEV_LOG"
  log "Menjalankan Vite dev server di http://$DEV_HOST:5173 (Ctrl+C untuk berhenti)..."
  (cd "$FRONTEND_DIR" && npm run dev -- --host "$DEV_HOST")
}

cmd_test() {
  need_cmd cargo
  ensure_node_deps
  log "Frontend typecheck (svelte-check + tsc)..."
  (cd "$FRONTEND_DIR" && npm run check)
  log "Rust format check..."
  cargo fmt --check
  log "Rust clippy..."
  cargo clippy --all-targets -- -D warnings
  log "Rust tests..."
  cargo test
  log "Semua pemeriksaan lulus."
}

cmd_help() {
  cat <<EOF
RestApiRust wrapper

Pemakaian:
  ./restapirust.sh <perintah> [argumen]

Perintah:
  start            Jalankan server di background (auto-build jika perlu)
  stop             Hentikan server background
  restart          Stop lalu start
  status           Tampilkan status proses + health check
  logs [-f]        Tampilkan log server (100 baris terakhir; -f untuk follow)
  health           Panggil GET /api/health
  run              Jalankan server di foreground
  dev              Jalankan backend (cargo run) + Vite dev server
  build [target]   Build frontend+backend (target: all|frontend|backend)
  test             npm run check, cargo fmt --check, clippy, cargo test
  help             Tampilkan bantuan ini

Konfigurasi:
  Variabel environment atau file .env di root proyek (opsional ENV_FILE=path).
  HOST (default 127.0.0.1), PORT (default 3000), DEV_HOST (default 127.0.0.1),
  LINES (jumlah baris logs, default 100).

Contoh:
  ./restapirust.sh build
  PORT=8080 ./restapirust.sh start
  ./restapirust.sh status
  ./restapirust.sh logs -f
  ./restapirust.sh restart

File runtime:
  PID  : $PID_FILE
  Log  : $LOG_FILE
EOF
}

main() {
  local cmd="${1:-}"
  if [ -n "$cmd" ]; then shift; fi
  case "$cmd" in
    start) cmd_start ;;
    stop) cmd_stop ;;
    restart) cmd_restart ;;
    status) cmd_status ;;
    logs) cmd_logs "$@" ;;
    health) cmd_health ;;
    run | serve) cmd_run ;;
    dev) cmd_dev ;;
    build) cmd_build "${1:-all}" ;;
    test | check) cmd_test ;;
    help | -h | --help | "") cmd_help ;;
    *)
      err "perintah tidak dikenal: $cmd"
      cmd_help >&2
      exit 2
      ;;
  esac
}

main "$@"
