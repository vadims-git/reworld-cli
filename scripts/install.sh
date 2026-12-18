#!/bin/sh
# Reworld bootstrap. This whole function is parsed before the first write.
reworld_install() (
    set -eu
    umask 077
    origin=${RW_ORIGIN:-__RW_ORIGIN__}
    case "$origin" in
      https://*|http://127.0.0.1:*|http://localhost:*) ;;
      *) echo "Use an HTTPS Reworld origin or a loopback test server." >&2; exit 1 ;;
    esac
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) artifact=rw-linux-x86_64 ;;
        Linux-aarch64) artifact=rw-linux-aarch64 ;;
        Darwin-arm64) artifact=rw-macos-aarch64 ;;
        Darwin-x86_64) artifact=rw-macos-x86_64 ;;
        *) echo "Unsupported platform. Choose a build on $origin/install" >&2; exit 1 ;;
    esac
    dir=${RW_HOME:-"$HOME/.reworld"}
    bin="$dir/bin"
    case "$dir" in /*) ;; *) echo "RW_HOME must be absolute" >&2; exit 1 ;; esac
    if [ -L "$dir" ] || [ -L "$bin" ] || [ -L "$bin/rw" ] || [ -L "$dir/origin" ]; then
        echo "Choose a directory without links." >&2; exit 1
    fi
    if [ -e "$bin/rw" ] && [ ! -f "$dir/installed.sha256" ]; then
        echo "Existing unmanaged rw left unchanged." >&2; exit 1
    fi
    mkdir -p "$bin"
    temp=$(mktemp -d "$bin/.rw.XXXXXXXX")
    trap 'rm -rf "$temp"' EXIT
    trap 'exit 1' INT TERM HUP
    checksum() {
        if command -v sha256sum >/dev/null; then sha256sum "$1" | awk '{print $1}'
        else shasum -a 256 "$1" | awk '{print $1}'; fi
    }
    if [ -e "$bin/rw" ] && [ "$(checksum "$bin/rw")" != "$(cat "$dir/installed.sha256")" ]; then
        echo "Existing rw was modified. Preserving it." >&2; exit 1
    fi
    curl -fsS --max-time 30 "$origin/releases/SHA256SUMS" -o "$temp/checksums"
    curl -fsS --max-time 30 "$origin/releases/SHA256SUMS.sig" -o "$temp/checksums.sig"
    printf '%s\n' '__RW_PUBLIC_KEY__' > "$temp/key.pem"
    openssl dgst -sha256 -verify "$temp/key.pem" -signature "$temp/checksums.sig" "$temp/checksums" >/dev/null || {
        echo "Release signature verification failed. Nothing installed." >&2; exit 1;
    }
    expected=$(awk -v file="$artifact" '$2==file {print $1}' "$temp/checksums")
    [ "${#expected}" -eq 64 ] || { echo "No published checksum for $artifact" >&2; exit 1; }
    curl -fsS --retry 2 --max-time 180 "$origin/releases/$artifact" -o "$temp/rw"
    [ "$(checksum "$temp/rw")" = "$expected" ] || { echo "Checksum mismatch. Nothing installed." >&2; exit 1; }
    chmod 755 "$temp/rw"
    version=$("$temp/rw" --version)
    case "$version" in 'rw Reworld '*) ;; *) echo "Unexpected binary." >&2; exit 1 ;; esac
    printf '%s\n' "$expected" > "$temp/hash"
    printf '%s\n' "$origin" > "$temp/origin"
    mv -f "$temp/rw" "$bin/rw"
    # On a case-sensitive filesystem support both spellings in our own bin directory.
    if [ ! -e "$bin/RW" ] && [ ! -L "$bin/RW" ]; then ln -s rw "$bin/RW"; fi
    mv -f "$temp/hash" "$dir/installed.sha256"
    mv -f "$temp/origin" "$dir/origin"
    printf 'Installed %s in %s\n' "$version" "$bin"
    case ":${PATH}:" in *":$bin:"*) ;; *)
        if command -v rw >/dev/null 2>&1 || command -v RW >/dev/null 2>&1; then
            echo "Another command already uses this name. PATH unchanged."
        elif [ -z "${RW_HOME:-}" ] && [ "${RW_NO_PATH:-0}" != 1 ]; then
            case "${SHELL:-}" in
                */zsh) rc="$HOME/.zshrc" ;;
                */bash) rc="$HOME/.bashrc" ;;
                *) rc="$HOME/.profile" ;;
            esac
            line='export PATH="$HOME/.reworld/bin:$PATH"'
            if [ ! -L "$rc" ] && ! grep -Fqx "$line" "$rc" 2>/dev/null; then
                printf '\n# Reworld CLI\n%s\n' "$line" >> "$rc"
            fi
        fi
        printf 'Use %s/rw now or add %s to PATH.\n' "$bin" "$bin"
    esac
    "$bin/rw" capabilities
)
reworld_install
