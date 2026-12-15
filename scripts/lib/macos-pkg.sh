#!/usr/bin/env bash
# Funções compartilhadas pelo build do `.pkg` do macOS (scripts/build-macos.sh) e pelo seu teste.
# O pacote NÃO pode ser relocável: antes do macOS 27, `pkgbuild` marca o bundle como relocável
# por padrão e o `installer` passa a atualizar qualquer cópia do app achada pelo
# `CFBundleIdentifier` (ex.: em ~/Downloads), em vez de /Applications (design D3 da change
# `auto-update-macos-pkg-com-senha`). Uso: `source scripts/lib/macos-pkg.sh`.

readonly PLISTBUDDY="/usr/libexec/PlistBuddy"
readonly KEY_RELOCATABLE="BundleIsRelocatable"
readonly KEY_VERSION_CHECKED="BundleIsVersionChecked"
readonly KEY_OVERWRITE_ACTION="BundleOverwriteAction"
readonly OVERWRITE_ACTION_UPGRADE="upgrade"
readonly PACKAGE_INFO_FILE="PackageInfo"
# Conta os filhos de <relocate>: `<relocate/>` vazio = 0 (aceito); com `<bundle .../>` = falha.
readonly RELOCATE_CHILDREN_XPATH="count(/pkg-info/relocate/*)"

# Fixa o component plist (gerado por `pkgbuild --analyze`) em TODOS os componentes:
# não relocável, versão conferida e sobrescrita por upgrade.
#   macos_pkg_pin_component_plist <component.plist>
macos_pkg_pin_component_plist() {
    local plist="$1" index=0 count=0
    [ -f "$plist" ] || { echo "Erro: component plist não encontrado: $plist" >&2; return 1; }
    while "$PLISTBUDDY" -c "Print :${index}" "$plist" >/dev/null 2>&1; do
        "$PLISTBUDDY" -c "Set :${index}:${KEY_RELOCATABLE} false" "$plist" 2>/dev/null \
            || "$PLISTBUDDY" -c "Add :${index}:${KEY_RELOCATABLE} bool false" "$plist" || return 1
        "$PLISTBUDDY" -c "Set :${index}:${KEY_VERSION_CHECKED} true" "$plist" 2>/dev/null \
            || "$PLISTBUDDY" -c "Add :${index}:${KEY_VERSION_CHECKED} bool true" "$plist" || return 1
        "$PLISTBUDDY" -c "Set :${index}:${KEY_OVERWRITE_ACTION} ${OVERWRITE_ACTION_UPGRADE}" "$plist" 2>/dev/null \
            || "$PLISTBUDDY" -c "Add :${index}:${KEY_OVERWRITE_ACTION} string ${OVERWRITE_ACTION_UPGRADE}" "$plist" || return 1
        index=$((index + 1))
        count=$index
    done
    if [ "$count" -eq 0 ]; then
        echo "Erro: o component plist não tem nenhum componente (pkgbuild --analyze não achou o bundle)." >&2
        return 1
    fi
}

# Gera o component plist com `pkgbuild --analyze` e o fixa.
#   macos_pkg_make_component_plist <root> <saída.plist>
macos_pkg_make_component_plist() {
    local root="$1" plist="$2"
    pkgbuild --analyze --root "$root" "$plist" || return 1
    macos_pkg_pin_component_plist "$plist"
}

# Falha (!= 0, mensagem clara) se o `PackageInfo` do `.pkg` tiver `<relocate>` com conteúdo.
#   macos_pkg_assert_not_relocatable <arquivo.pkg>
macos_pkg_assert_not_relocatable() {
    local pkg="$1" tmp expand info children status=0
    [ -f "$pkg" ] || { echo "Erro: pacote não encontrado: $pkg" >&2; return 1; }
    tmp="$(mktemp -d)"
    expand="$tmp/expanded"
    if ! pkgutil --expand "$pkg" "$expand" >/dev/null; then
        echo "Erro: pkgutil --expand falhou em $pkg." >&2
        rm -rf "$tmp"
        return 1
    fi
    # Pacote "flat" de um componente tem o PackageInfo na raiz; distribuição, em <id>.pkg/.
    local found=0
    while IFS= read -r info; do
        found=1
        children="$(xmllint --xpath "$RELOCATE_CHILDREN_XPATH" "$info" 2>/dev/null || echo "?")"
        if [ "$children" != "0" ]; then
            echo "Erro: o .pkg é RELOCÁVEL (<relocate> com conteúdo em ${info#"$expand"/}); o installer atualizaria qualquer cópia do app pelo CFBundleIdentifier. Confira o --component-plist (${KEY_RELOCATABLE}=false)." >&2
            status=1
        fi
    done < <(find "$expand" -name "$PACKAGE_INFO_FILE" -type f)
    if [ "$found" -eq 0 ]; then
        echo "Erro: $PACKAGE_INFO_FILE não encontrado em $pkg." >&2
        status=1
    fi
    rm -rf "$tmp"
    return "$status"
}
