#!/usr/bin/env bash
# ==============================================================================
# Experienced LLMs: Slim Cross-Platform Installer (Linux / macOS / WSL)
# Usage:
#   curl -fsSL https://github.com/developer88/experienced-llms/releases/latest/download/install.sh | bash
# ==============================================================================
set -e

REPO="developer88/experienced-llms"
VERSION_TAG="latest"
BIN_DIR="${HOME}/.local/bin"
EXPERIENCED_HOME="${EXPERIENCED_LLMS_HOME:-${HOME}/.experienced-llms}"
TARGET_BIN="${BIN_DIR}/experienced-llms"

# Colors (enabled only for interactive terminals)
if [ -t 1 ] && [ "${TERM:-}" != "dumb" ]; then
  RESET='\033[0m'
  BOLD='\033[1m'
  CYAN='\033[36m'
  GREEN='\033[32m'
  YELLOW='\033[33m'
  RED='\033[31m'
  GRAY='\033[90m'
else
  RESET='' BOLD='' CYAN='' GREEN='' YELLOW='' RED='' GRAY=''
fi

step_ok()   { printf "  %b[+]%b %b%s%b%b%s%b\n" "$GREEN" "$RESET" "$BOLD" "$1" "$RESET" "$GRAY" "${2:+ ($2)}" "$RESET"; }
step_warn() { printf "  %b[!]%b %s\n" "$YELLOW" "$RESET" "$1"; }
step_err()  { printf "  %b[-]%b Error: %s\n" "$RED" "$RESET" "$1" >&2; }

download_file() {
  local url="$1" dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    return 1
  fi
}

verify_sha256_checksum() {
  local file_path="$1" asset_name="$2" sums_file="$3"
  local expected_hash=""
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    local hash file_entry
    hash=$(printf '%s\n' "$line" | awk '{print $1}')
    file_entry=$(printf '%s\n' "$line" | awk '{print $2}' | sed 's/^\*//; s/^\.\///')
    if [ "$file_entry" = "$asset_name" ]; then
      expected_hash=$(printf '%s' "$hash" | tr '[:upper:]' '[:lower:]')
      break
    fi
  done < "$sums_file"

  if [ -z "$expected_hash" ]; then
    step_err "Checksum entry for '${asset_name}' not found in SHA256SUMS.txt"
    return 1
  fi

  local actual_hash=""
  if command -v sha256sum >/dev/null 2>&1; then
    actual_hash=$(sha256sum "$file_path" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')
  elif command -v shasum >/dev/null 2>&1; then
    actual_hash=$(shasum -a 256 "$file_path" | awk '{print $1}' | tr '[:upper:]' '[:lower:]')
  elif command -v openssl >/dev/null 2>&1; then
    actual_hash=$(openssl dgst -sha256 "$file_path" | awk '{print $NF}' | tr '[:upper:]' '[:lower:]')
  else
    step_err "No SHA-256 tool found (sha256sum, shasum, or openssl)"
    return 1
  fi

  if [ "$actual_hash" != "$expected_hash" ]; then
    step_err "SHA-256 mismatch for '${asset_name}' (expected ${expected_hash}, got ${actual_hash})"
    return 1
  fi
}

mkdir -p "$BIN_DIR" "$EXPERIENCED_HOME"

printf "\n%b%bExperienced LLMs%b  %bAutonomous global learning for AI coding agents%b\n\n" \
  "$CYAN" "$BOLD" "$RESET" "$GRAY" "$RESET"

# 1. Detect OS and Architecture
OS="$(uname -s)"
ARCH="$(uname -m)"
LIBC_FLAVOR=""

case "$OS" in
  Linux*)
    if ldd /bin/ls 2>&1 | grep -qi "musl"; then LIBC_FLAVOR="musl"; else LIBC_FLAVOR="gnu"; fi
    case "$ARCH" in
      x86_64|amd64)   ASSET_NAME="experienced-llms-linux-x86_64-${LIBC_FLAVOR}" ;;
      aarch64|arm64)  ASSET_NAME="experienced-llms-linux-aarch64-${LIBC_FLAVOR}" ;;
      *) step_err "Unsupported Linux architecture: ${ARCH}"; exit 1 ;;
    esac
    ;;
  Darwin*)
    case "$ARCH" in
      x86_64)         ASSET_NAME="experienced-llms-darwin-x86_64" ;;
      arm64|aarch64)  ASSET_NAME="experienced-llms-darwin-arm64" ;;
      *) step_err "Unsupported macOS architecture: ${ARCH}"; exit 1 ;;
    esac
    ;;
  *)
    step_err "Unsupported OS: ${OS} (On Windows, use install.ps1 in PowerShell)"
    exit 1
    ;;
esac

step_ok "Platform detected" "${OS} ${ARCH}${LIBC_FLAVOR:+ ($LIBC_FLAVOR)}"

# 2. Local repo install (dist / target/release / Cargo source)
INSTALLED_LOCAL=false
SCRIPT_DIR=""
if [ -n "${BASH_SOURCE[0]:-}" ] && [ -f "${BASH_SOURCE[0]:-}" ]; then
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi

if [ -n "$SCRIPT_DIR" ]; then
  if [ -f "${SCRIPT_DIR}/dist/${ASSET_NAME}" ]; then
    cp "${SCRIPT_DIR}/dist/${ASSET_NAME}" "$TARGET_BIN"
    chmod +x "$TARGET_BIN"
    step_ok "Installed from local dist" "${SCRIPT_DIR}/dist/${ASSET_NAME}"
    INSTALLED_LOCAL=true
  elif [ -f "${SCRIPT_DIR}/target/release/experienced-llms" ]; then
    cp "${SCRIPT_DIR}/target/release/experienced-llms" "$TARGET_BIN"
    chmod +x "$TARGET_BIN"
    step_ok "Installed from local release build" "${SCRIPT_DIR}/target/release/experienced-llms"
    INSTALLED_LOCAL=true
  elif [ -f "${SCRIPT_DIR}/Cargo.toml" ] && command -v cargo >/dev/null 2>&1; then
    step_ok "Building from local Cargo source"
    (cd "$SCRIPT_DIR" && cargo build --release)
    cp "${SCRIPT_DIR}/target/release/experienced-llms" "$TARGET_BIN"
    chmod +x "$TARGET_BIN"
    INSTALLED_LOCAL=true
  fi
fi

# 3. Remote GitHub Release download + SHA-256 verification
if [ "$INSTALLED_LOCAL" = false ]; then
  DOWNLOAD_URL="https://github.com/${REPO}/releases/${VERSION_TAG}/download/${ASSET_NAME}"
  SUMS_URL="https://github.com/${REPO}/releases/${VERSION_TAG}/download/SHA256SUMS.txt"
  TMP_BIN="$(mktemp "${TMPDIR:-/tmp}/exp_bin_XXXXXX")"
  TMP_SUMS="$(mktemp "${TMPDIR:-/tmp}/exp_sums_XXXXXX")"
  DOWNLOADED_ASSET="$ASSET_NAME"
  DOWNLOAD_SUCCESS=false

  if download_file "$DOWNLOAD_URL" "$TMP_BIN"; then
    DOWNLOAD_SUCCESS=true
  elif [ "$OS" = "Linux" ] && [ "$LIBC_FLAVOR" = "musl" ] && [ "$ARCH" = "x86_64" ]; then
    FALLBACK_ASSET="experienced-llms-linux-x86_64-gnu"
    step_warn "Trying GNU libc fallback: ${FALLBACK_ASSET}"
    if download_file "https://github.com/${REPO}/releases/${VERSION_TAG}/download/${FALLBACK_ASSET}" "$TMP_BIN"; then
      DOWNLOADED_ASSET="$FALLBACK_ASSET"
      DOWNLOAD_SUCCESS=true
    fi
  fi

  if [ "$DOWNLOAD_SUCCESS" = true ]; then
    if ! download_file "$SUMS_URL" "$TMP_SUMS"; then
      rm -f "$TMP_BIN" "$TMP_SUMS"
      step_err "Failed to download SHA256SUMS.txt from ${SUMS_URL}"
      exit 1
    fi

    TMP_SIG="${TMP_SUMS}.minisig"
    if download_file "${SUMS_URL}.minisig" "$TMP_SIG" 2>/dev/null; then
      if command -v minisign >/dev/null 2>&1 && [ -n "${EXPERIENCED_LLMS_MINISIGN_PUBKEY:-}" ]; then
        if ! minisign -Vm "$TMP_SUMS" -x "$TMP_SIG" -P "$EXPERIENCED_LLMS_MINISIGN_PUBKEY" >/dev/null 2>&1; then
          rm -f "$TMP_BIN" "$TMP_SUMS" "$TMP_SIG"
          step_err "Minisign signature verification failed for SHA256SUMS.txt"
          exit 1
        fi
        step_ok "Verified minisign signature" "SHA256SUMS.txt"
      elif [ "${EXPERIENCED_LLMS_REQUIRE_SIG:-0}" = "1" ]; then
        rm -f "$TMP_BIN" "$TMP_SUMS" "$TMP_SIG"
        step_err "EXPERIENCED_LLMS_REQUIRE_SIG=1 requires 'minisign' and EXPERIENCED_LLMS_MINISIGN_PUBKEY"
        exit 1
      fi
      rm -f "$TMP_SIG"
    elif [ "${EXPERIENCED_LLMS_REQUIRE_SIG:-0}" = "1" ]; then
      rm -f "$TMP_BIN" "$TMP_SUMS"
      step_err "EXPERIENCED_LLMS_REQUIRE_SIG=1 set, but SHA256SUMS.txt.minisig was not found"
      exit 1
    fi

    if ! verify_sha256_checksum "$TMP_BIN" "$DOWNLOADED_ASSET" "$TMP_SUMS"; then
      rm -f "$TMP_BIN" "$TMP_SUMS"
      exit 1
    fi

    step_ok "Verified SHA-256 checksum" "$DOWNLOADED_ASSET"
    mv "$TMP_BIN" "$TARGET_BIN"
    rm -f "$TMP_SUMS"
    chmod +x "$TARGET_BIN"
  else
    rm -f "$TMP_BIN" "$TMP_SUMS"
    step_warn "Prebuilt binary not available for ${OS} (${ARCH})."
    if command -v cargo >/dev/null 2>&1; then
      PINNED_TAG=""
      if [ "$VERSION_TAG" != "latest" ]; then
        PINNED_TAG="$VERSION_TAG"
      elif command -v curl >/dev/null 2>&1; then
        PINNED_TAG="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest" 2>/dev/null | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n1 || true)"
      fi
      if [ -n "$PINNED_TAG" ]; then
        step_ok "Building via Cargo from tag ${PINNED_TAG}"
        cargo install --git "https://github.com/${REPO}" --tag "$PINNED_TAG" --bin experienced-llms --root "${HOME}/.local"
      elif [ "${EXPERIENCED_LLMS_ALLOW_UNPINNED:-0}" = "1" ]; then
        step_warn "EXPERIENCED_LLMS_ALLOW_UNPINNED=1 set; building from unpinned main branch"
        cargo install --git "https://github.com/${REPO}" --bin experienced-llms --root "${HOME}/.local"
      else
        step_err "Could not resolve a release tag for pinned Cargo build. Set EXPERIENCED_LLMS_ALLOW_UNPINNED=1 to build from main."
        exit 1
      fi
    else
      echo "[-] Error: No prebuilt binary found and Cargo is not installed on this system."
      echo ""
      echo "To build Experienced LLMs from source:"
      echo "  1. Install Rust toolchain: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
      echo "  2. Install via Cargo:      cargo install --git https://github.com/${REPO}"
      exit 1
    fi
  fi
fi

step_ok "Binary installed" "$TARGET_BIN"

# 4. PATH setup
if [[ ":$PATH:" != *":${BIN_DIR}:"* ]]; then
  export PATH="${BIN_DIR}:${PATH}"
  SHELL_PROFILE=""
  if [ -n "${ZSH_VERSION:-}" ] || [ -f "${HOME}/.zshrc" ]; then
    SHELL_PROFILE="${HOME}/.zshrc"
  elif [ -f "${HOME}/.bashrc" ]; then
    SHELL_PROFILE="${HOME}/.bashrc"
  elif [ -f "${HOME}/.profile" ]; then
    SHELL_PROFILE="${HOME}/.profile"
  fi
  if [ -n "$SHELL_PROFILE" ] && ! grep -qs 'export PATH=.*\.local/bin' "$SHELL_PROFILE"; then
    printf '\n# Experienced LLMs PATH\nexport PATH="$HOME/.local/bin:$PATH"\n' >> "$SHELL_PROFILE"
    step_ok "Added ~/.local/bin to PATH" "$SHELL_PROFILE"
  fi
fi

# 5. Initialize storage, skill, and agent hooks
if "$TARGET_BIN" init --help 2>&1 | grep -q -- '--yes'; then
  "$TARGET_BIN" init --yes >/dev/null 2>&1 || "$TARGET_BIN" init --yes
else
  "$TARGET_BIN" init >/dev/null 2>&1 || "$TARGET_BIN" init
fi
step_ok "Memory engine initialized" "$EXPERIENCED_HOME"

# 6. Summary
INSTALLED_VER="2.0.0"
VER_STR="$("$TARGET_BIN" --version 2>&1 || true)"
if [[ "$VER_STR" =~ experienced-llms[[:space:]]+([0-9a-zA-Z\.\-]+) ]]; then
  INSTALLED_VER="${BASH_REMATCH[1]}"
fi

printf "\n%b%bInstalled Experienced LLMs v%s%b\n" "$GREEN" "$BOLD" "$INSTALLED_VER" "$RESET"
printf "  Binary:   %s\n" "$TARGET_BIN"
printf "  Storage:  %s\n" "$EXPERIENCED_HOME"
printf "\nNext steps:\n"
printf "  experienced-llms config --llm \"agy -p --disable-slash-commands --model gemini-helium-low\"\n"
printf "  experienced-llms doctor\n"
printf "  experienced-llms status\n\n"
