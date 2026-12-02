#!/usr/bin/env bash
# Installe la règle udev permettant à Support Step Recorder de lire les
# périphériques /dev/input (backend evdev) sous Wayland, sans ajouter
# l'utilisateur au groupe `input`. À lancer en administrateur (sudo).
#
# Depuis une archive de release (./ssr à côté de ./packaging/), installe aussi
# l'application : /usr/local/bin/ssr + l'entrée du menu des applications.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
RULE_DST=/etc/udev/rules.d/60-ssr-input.rules
RULE_SRC="$HERE/60-ssr-input.rules"
BIN_SRC="$HERE/../ssr"
BIN_DST=/usr/local/bin/ssr
DESKTOP_DST=/usr/local/share/applications/support-step-recorder.desktop
ICON_DST=/usr/local/share/icons/hicolor/scalable/apps/support-step-recorder.svg

if [ "$(id -u)" -ne 0 ]; then
    echo "Ce script doit être lancé en root : sudo $0" >&2
    exit 1
fi

# ── Dépendances d'exécution ─────────────────────────────────────────
# Deux catégories, vérifiées différemment car les noms de paquets des
# bibliothèques varient trop (ex. la transition time64 de Debian/Ubuntu
# renomme libpipewire-0.3-0 en libpipewire-0.3-0t64) pour être fiables :
#
# 1. Bibliothèques liées par le binaire (X11, pipewire) : on demande
#    directement à `ldd` lesquelles manquent réellement, peu importe leur
#    nom de paquet, puis on essaie quelques noms candidats connus.
# 2. Services dont ssr dépend sans y être lié (portail XDG pour les
#    captures Wayland, bus AT-SPI pour la détection des champs de mot de
#    passe) : leur nom de paquet est stable, on le vérifie directement.
#
# Testé sur apt (Debian/Ubuntu) ; dnf/pacman/zypper sont une meilleure
# estimation, moins éprouvée.
detect_pm() {
    if command -v apt-get >/dev/null 2>&1; then
        echo apt
    elif command -v dnf >/dev/null 2>&1; then
        echo dnf
    elif command -v pacman >/dev/null 2>&1; then
        echo pacman
    elif command -v zypper >/dev/null 2>&1; then
        echo zypper
    fi
}

pm_install() {
    local pm="$1"
    shift
    case "$pm" in
        apt) apt-get update -qq && apt-get install -y "$@" ;;
        dnf) dnf install -y "$@" ;;
        pacman) pacman -Sy --noconfirm "$@" ;;
        zypper) zypper --non-interactive install "$@" ;;
    esac
}

# Un nom de paquet fournissant chaque bibliothèque manquante, essayés dans
# l'ordre jusqu'au premier qui s'installe (couvre la variante `t64`).
candidates_for_soname() {
    case "$1" in
        libX11.so.6) echo "libx11-6 libX11" ;;
        libxcb.so.1) echo "libxcb1 libxcb" ;;
        libXau.so.6) echo "libxau6 libXau" ;;
        libXdmcp.so.6) echo "libxdmcp6 libXdmcp" ;;
        libpipewire-0.3.so.0) echo "libpipewire-0.3-0t64 libpipewire-0.3-0 pipewire-libs" ;;
        *) echo "" ;;
    esac
}

check_libraries() {
    local pm="$1" bin="$2"
    local missing_sonames
    missing_sonames=$(ldd "$bin" 2>/dev/null | awk '/=> not found/ {print $1}')
    if [ -z "$missing_sonames" ]; then
        return
    fi
    echo "Bibliothèques manquantes / missing libraries: $missing_sonames"
    if [ -z "$pm" ]; then
        echo "⚠ Gestionnaire de paquets non reconnu : installez vous-même les bibliothèques ci-dessus."
        echo "⚠ Unrecognized package manager: please install the libraries above yourself."
        return
    fi
    local soname
    for soname in $missing_sonames; do
        local tried=0
        for candidate in $(candidates_for_soname "$soname"); do
            tried=1
            if pm_install "$pm" "$candidate"; then
                break
            fi
        done
        if [ "$tried" -eq 0 ]; then
            echo "⚠ Paquet inconnu pour $soname : installez-le vous-même / unknown package for $soname: please install it yourself."
        fi
    done
}

check_services() {
    local pm="$1"
    local missing=()
    # Présent sous quasiment tous les environnements de bureau modernes ;
    # ce test est un filet de sécurité pour les installations minimales.
    if ! command -v xdg-desktop-portal >/dev/null 2>&1 \
        && [ ! -x /usr/libexec/xdg-desktop-portal ]; then
        missing+=(xdg-desktop-portal)
    fi
    if ! command -v at-spi-bus-launcher >/dev/null 2>&1 \
        && [ ! -x /usr/libexec/at-spi-bus-launcher ]; then
        missing+=(at-spi2-core)
    fi
    if [ ${#missing[@]} -eq 0 ]; then
        return
    fi
    echo "Services manquants / missing services: ${missing[*]}"
    if [ -z "$pm" ]; then
        echo "⚠ Gestionnaire de paquets non reconnu : installez vous-même ${missing[*]}."
        echo "⚠ Unrecognized package manager: please install ${missing[*]} yourself."
        return
    fi
    pm_install "$pm" "${missing[@]}" \
        || echo "⚠ Installation automatique incomplète : installez vous-même ${missing[*]} / automatic install incomplete: please install ${missing[*]} yourself."
}

check_and_install_deps() {
    echo "Vérification des dépendances / checking dependencies…"
    local pm
    pm=$(detect_pm)
    # Vérifie le binaire de l'archive de release qui va être installé, sinon
    # celui déjà en place (script relancé pour la seule règle udev).
    local bin="$BIN_SRC"
    [ -x "$bin" ] || bin="$BIN_DST"
    if [ -x "$bin" ]; then
        check_libraries "$pm" "$bin"
    fi
    check_services "$pm"
    echo "✓ Dépendances vérifiées / dependencies checked."
}

check_and_install_deps

# ── L'application (archive de release seulement) ────────────────────
if [ -f "$BIN_SRC" ]; then
    install -D -m 0755 "$BIN_SRC" "$BIN_DST"
    install -D -m 0644 "$HERE/support-step-recorder.desktop" "$DESKTOP_DST"
    install -D -m 0644 "$HERE/support-step-recorder.svg" "$ICON_DST"
    if command -v restorecon >/dev/null 2>&1; then
        restorecon "$BIN_DST" "$DESKTOP_DST" "$ICON_DST" || true
    fi
    command -v update-desktop-database >/dev/null 2>&1 \
        && update-desktop-database -q /usr/local/share/applications || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 \
        && gtk-update-icon-cache -q -t /usr/local/share/icons/hicolor || true
    echo "✓ Application installée / app installed: $BIN_DST"
    echo "  Lancer / launch: Activités → « Support Step Recorder », ou / or: ssr"
fi

# Nettoie une éventuelle ancienne version (numérotée 99, qui posait le tag
# `uaccess` trop tard pour que systemd-logind applique l'ACL).
rm -f /etc/udev/rules.d/99-ssr-input.rules

install -m 0644 "$RULE_SRC" "$RULE_DST"
# SELinux (RHEL, Fedora…) : remet le contexte par défaut du dossier des
# règles, au cas où le fichier source portait un autre label.
if command -v restorecon >/dev/null 2>&1; then
    restorecon "$RULE_DST" || true
fi
udevadm control --reload-rules
udevadm trigger --subsystem-match=input

echo "✓ Règle installée / rule installed: $RULE_DST"


echo
echo "  Reconnectez votre session pour activer la capture clavier/souris."
echo "  Log out and back in to enable keyboard/mouse capture."
echo "  Désinstaller / uninstall:"
echo "    sudo rm -f $RULE_DST $BIN_DST $DESKTOP_DST $ICON_DST"
echo "    sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=input"
