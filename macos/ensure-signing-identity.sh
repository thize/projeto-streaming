#!/bin/sh
# Ensures a stable local self-signed code-signing identity exists in the user's
# login keychain so macOS TCC pins `identifier + certificate leaf` across
# rebuilds and reinstalls (identical to Pacebar's approach), instead of ad-hoc
# `cdhash` which invalidates Accessibility, Screen Recording, Camera, Mic, and
# Local Network grants on every rebuild.
#
# Prints the signing identity (40-char SHA-1 hash, or explicit STREAM_SIGN_IDENTITY)
# to stdout.
set -eu

if [ -n "${STREAM_SIGN_IDENTITY:-}" ]; then
  printf '%s\n' "$STREAM_SIGN_IDENTITY"
  exit 0
fi

CERT_NAME="Stream Local Signing"
KEY_DIR="$HOME/.stream-signing"
KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

find_hash() {
  # Intentionally omit `-v`: self-signed local certs are not trusted as a root CA,
  # and codesign / TCC pin the leaf certificate hash without requiring root trust.
  security find-identity -p codesigning 2>/dev/null \
    | awk -v name="\"$CERT_NAME\"" 'index($0, name) { print $2; exit }'
}

HASH="$(find_hash || true)"
if [ -n "$HASH" ]; then
  printf '%s\n' "$HASH"
  exit 0
fi

mkdir -p "$KEY_DIR"
chmod 700 "$KEY_DIR"

CONF="$KEY_DIR/openssl.cnf"
cat > "$CONF" <<'CNF'
[req]
distinguished_name = dn
x509_extensions = v3_codesign
prompt = no

[dn]
CN = Stream Local Signing

[v3_codesign]
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
basicConstraints = critical, CA:false
CNF

if [ ! -f "$KEY_DIR/key.pem" ] || [ ! -f "$KEY_DIR/cert.pem" ]; then
  openssl req -x509 -newkey rsa:2048 -nodes \
    -keyout "$KEY_DIR/key.pem" \
    -out "$KEY_DIR/cert.pem" \
    -days 3650 \
    -config "$CONF" >/dev/null 2>&1
  chmod 600 "$KEY_DIR/key.pem"
  chmod 644 "$KEY_DIR/cert.pem"
fi

if [ ! -f "$KEY_DIR/p12-password.txt" ]; then
  openssl rand -hex 16 > "$KEY_DIR/p12-password.txt"
  chmod 600 "$KEY_DIR/p12-password.txt"
fi
PASS="$(cat "$KEY_DIR/p12-password.txt")"

if [ ! -f "$KEY_DIR/Stream-Local-Signing.p12" ]; then
  # macOS Security.framework rejects OpenSSL 3's default PBES2/SHA-256 PKCS#12 MAC.
  openssl pkcs12 -export -legacy \
    -inkey "$KEY_DIR/key.pem" \
    -in "$KEY_DIR/cert.pem" \
    -name "$CERT_NAME" \
    -out "$KEY_DIR/Stream-Local-Signing.p12" \
    -passout "pass:$PASS" >/dev/null 2>&1
  chmod 600 "$KEY_DIR/Stream-Local-Signing.p12"
fi

security import "$KEY_DIR/Stream-Local-Signing.p12" \
  -k "$KEYCHAIN" \
  -P "$PASS" \
  -T /usr/bin/codesign \
  -T /usr/bin/security >/dev/null

HASH="$(find_hash || true)"
if [ -z "$HASH" ]; then
  echo "error: failed to locate \"$CERT_NAME\" after keychain import" >&2
  exit 1
fi

printf '%s\n' "$HASH"
