#!/usr/bin/env bash
# Testes de scripts/lib/macos-pkg.sh (component plist não relocável + checagem de <relocate>).
# Roda só no macOS (pkgbuild/pkgutil/PlistBuddy); em outros sistemas pula com aviso.
# Uso: ./scripts/tests/macos_pkg_test.sh
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly FAKE_ID="com.fake.dbmodeling"
readonly FAKE_VERSION="1.0"
readonly FAKE_APP="Applications/Fake.app"

if [ "$(uname -s)" != "Darwin" ]; then
    echo "AVISO - fora do macOS: macos_pkg_test PULADO."
    exit 0
fi

SANDBOX="$(mktemp -d)"
trap 'rm -rf "$SANDBOX"' EXIT
# shellcheck source=../lib/macos-pkg.sh
source "$HERE/../lib/macos-pkg.sh"

FAILS=0
ok() { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; FAILS=$((FAILS + 1)); }
expect_ok() { local name="$1"; shift; if "$@" >"$SANDBOX/out" 2>&1; then ok "$name"; else fail "$name"; sed 's/^/       /' "$SANDBOX/out"; fi; }
expect_err() { local name="$1"; shift; if "$@" >"$SANDBOX/out" 2>&1; then fail "$name (deveria falhar)"; else ok "$name"; fi; }

ROOT="$SANDBOX/root"
mkdir -p "$ROOT/$FAKE_APP/Contents/MacOS"
cat > "$ROOT/$FAKE_APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$FAKE_ID</string>
<key>CFBundleShortVersionString</key><string>$FAKE_VERSION</string>
<key>CFBundleVersion</key><string>$FAKE_VERSION</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
printf '#!/bin/sh\n' > "$ROOT/$FAKE_APP/Contents/MacOS/fake"
chmod 0755 "$ROOT/$FAKE_APP/Contents/MacOS/fake"

build_pkg() { # build_pkg <saída.pkg> [component.plist]
    local out="$1" args=()
    [ -n "${2:-}" ] && args=(--component-plist "$2")
    pkgbuild --identifier "$FAKE_ID" --version "$FAKE_VERSION" --root "$ROOT" \
        --install-location "/" ${args[@]+"${args[@]}"} "$out"
}
plist_value() { "$PLISTBUDDY" -c "Print :0:$2" "$1"; }

# --- component plist ----------------------------------------------------------------------------
expect_ok  "gera o component plist"                      macos_pkg_make_component_plist "$ROOT" "$SANDBOX/c.plist"
[ "$(plist_value "$SANDBOX/c.plist" "$KEY_RELOCATABLE")" = "false" ] && ok "BundleIsRelocatable=false" || fail "BundleIsRelocatable=false"
[ "$(plist_value "$SANDBOX/c.plist" "$KEY_VERSION_CHECKED")" = "true" ] && ok "BundleIsVersionChecked=true" || fail "BundleIsVersionChecked=true"
[ "$(plist_value "$SANDBOX/c.plist" "$KEY_OVERWRITE_ACTION")" = "$OVERWRITE_ACTION_UPGRADE" ] && ok "BundleOverwriteAction=upgrade" || fail "BundleOverwriteAction=upgrade"

# Um plist que já veio relocável e com outra ação é corrigido (Set, não só Add).
cp "$SANDBOX/c.plist" "$SANDBOX/dirty.plist"
"$PLISTBUDDY" -c "Set :0:$KEY_RELOCATABLE true" "$SANDBOX/dirty.plist"
"$PLISTBUDDY" -c "Set :0:$KEY_OVERWRITE_ACTION update" "$SANDBOX/dirty.plist"
expect_ok  "fixa um plist sujo"                          macos_pkg_pin_component_plist "$SANDBOX/dirty.plist"
[ "$(plist_value "$SANDBOX/dirty.plist" "$KEY_RELOCATABLE")" = "false" ] && ok "plist sujo vira não relocável" || fail "plist sujo vira não relocável"

# Vários componentes: todos são fixados.
printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><array><dict><key>RootRelativeBundlePath</key><string>A.app</string></dict><dict><key>RootRelativeBundlePath</key><string>B.app</string></dict></array></plist>\n' > "$SANDBOX/multi.plist"
expect_ok  "fixa vários componentes"                     macos_pkg_pin_component_plist "$SANDBOX/multi.plist"
[ "$("$PLISTBUDDY" -c "Print :1:$KEY_RELOCATABLE" "$SANDBOX/multi.plist")" = "false" ] && ok "2º componente também fixado" || fail "2º componente também fixado"

printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><array/></plist>\n' > "$SANDBOX/empty.plist"
expect_err "plist sem componentes falha"                 macos_pkg_pin_component_plist "$SANDBOX/empty.plist"
expect_err "plist inexistente falha"                     macos_pkg_pin_component_plist "$SANDBOX/nao-existe.plist"

# --- checagem de <relocate> -----------------------------------------------------------------------
expect_ok  "pkg com component plist fixado"              build_pkg "$SANDBOX/good.pkg" "$SANDBOX/c.plist"
expect_ok  "pkg não relocável passa na checagem"         macos_pkg_assert_not_relocatable "$SANDBOX/good.pkg"

"$PLISTBUDDY" -c "Set :0:$KEY_RELOCATABLE true" "$SANDBOX/dirty.plist"
expect_ok  "pkg relocável é construído (caso negativo)"  build_pkg "$SANDBOX/reloc.pkg" "$SANDBOX/dirty.plist"
expect_err "pkg relocável falha na checagem"             macos_pkg_assert_not_relocatable "$SANDBOX/reloc.pkg"
grep -q "RELOCÁVEL" "$SANDBOX/out" && ok "mensagem de erro é clara" || fail "mensagem de erro é clara"
expect_err "pkg inexistente falha"                       macos_pkg_assert_not_relocatable "$SANDBOX/nao-existe.pkg"

echo
if [ "$FAILS" -ne 0 ]; then
    echo "macos_pkg_test: $FAILS falha(s)"
    exit 1
fi
echo "macos_pkg_test: tudo ok"
