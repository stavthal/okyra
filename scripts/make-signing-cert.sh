#!/usr/bin/env bash
# Makes "Okyra Local Signing", a self signed code signing certificate in
# your login keychain, for signing Okyra Helper.app on this Mac only
# (owner decision 2026-11-20: self signed until B8). macOS then keeps the
# helper's Accessibility grant across rebuilds. Run it once, yourself: it
# adds a key to your keychain. Gatekeeper is not changed and nothing is
# marked trusted.
# Usage: scripts/make-signing-cert.sh
set -euo pipefail

name="Okyra Local Signing"
if security find-certificate -c "$name" >/dev/null 2>&1; then
  echo "$name already exists"
  exit 0
fi
dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
cat >"$dir/cert.cnf" <<CNF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $name
[ext]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
CNF
/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
  -config "$dir/cert.cnf" -keyout "$dir/key.pem" -out "$dir/cert.pem" 2>/dev/null
pass="$(/usr/bin/openssl rand -hex 16)"
/usr/bin/openssl pkcs12 -export -inkey "$dir/key.pem" -in "$dir/cert.pem" \
  -name "$name" -passout "pass:$pass" -out "$dir/id.p12" 2>/dev/null
security import "$dir/id.p12" -k "$HOME/Library/Keychains/login.keychain-db" \
  -P "$pass" -T /usr/bin/codesign >/dev/null
echo "made $name; now run scripts/install-local.sh"
