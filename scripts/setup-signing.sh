#!/bin/sh
# One-time: create a local, self-signed code-signing certificate for Affiche.
#
# Why: macOS remembers privacy permissions per code signature. An ad-hoc signature changes
# on every build, so every rebuild lost the Accessibility / Screen Recording grants.
# A fixed certificate keeps the same identity across rebuilds, so you grant them once.
#
# The certificate lives in its own keychain (affiche-signing) so no login password or
# prompt is needed. It only signs this app on this Mac; nothing else trusts it.
set -eu
NAME="Affiche Local Signing"
KC="$HOME/Library/Keychains/affiche-signing.keychain-db"
KC_PASS="affiche-local"

if security find-certificate -c "$NAME" "$KC" >/dev/null 2>&1; then
  echo "Signing identity already set up."
  exit 0
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/cert.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
# Use macOS LibreSSL so the PKCS#12 file is compatible with security import,
# even when Homebrew OpenSSL comes first on PATH.
/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 7300 \
  -keyout "$TMP/key.pem" -out "$TMP/cert.pem" -config "$TMP/cert.cnf" 2>/dev/null
/usr/bin/openssl pkcs12 -export -inkey "$TMP/key.pem" -in "$TMP/cert.pem" \
  -out "$TMP/id.p12" -passout pass:affiche -name "$NAME" 2>/dev/null

[ -f "$KC" ] || security create-keychain -p "$KC_PASS" "$KC"
security set-keychain-settings "$KC"   # never auto-lock
security unlock-keychain -p "$KC_PASS" "$KC"
security import "$TMP/id.p12" -k "$KC" -P affiche -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KC_PASS" "$KC" >/dev/null

# Add our keychain to the search list, keeping the existing ones.
EXISTING=$(security list-keychains -d user | sed 's/[" ]//g')
case "$EXISTING" in
  *affiche-signing*) ;;
  *) security list-keychains -d user -s $EXISTING "$KC" ;;
esac
echo "Created signing identity: $NAME"
