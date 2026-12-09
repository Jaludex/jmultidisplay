%{!?_udevrulesdir: %global _udevrulesdir /usr/lib/udev/rules.d}

Name:           jmultidisplay
Version:        1.0.3
Release:        1%{?dist}
Summary:        Secondary display and multitouch host for Android devices

License:        GPL-3.0-or-later
URL:            https://github.com/Jaludex/jmultidisplay

Requires:       gstreamer1
Requires:       gstreamer1-plugins-base
Requires:       gstreamer1-plugins-good
Requires:       gstreamer1-plugins-bad-free
Requires:       pipewire-gstreamer
Recommends:     android-tools

# Binario compilado previamente por build-rpm.sh
%global debug_package %{nil}

%description
JMultiDisplay turns an Android phone or tablet into a secondary virtual display
with multitouch input over USB (ADB) or encrypted local WiFi.

%install
cp "%{_sourcedir}/LICENSE" "%{_sourcedir}/THIRD_PARTY_LICENSES.md" .
install -Dm755 "%{_sourcedir}/jmultidisplay-host" "%{buildroot}%{_bindir}/jmultidisplay-host"
install -Dm644 "%{_sourcedir}/jmultidisplay.desktop" "%{buildroot}%{_datadir}/applications/jmultidisplay.desktop"
install -Dm644 "%{_sourcedir}/99-jmultidisplay-uinput.rules" "%{buildroot}%{_udevrulesdir}/99-jmultidisplay-uinput.rules"

for sz in 32 64 128 256 512; do
    install -Dm644 "%{_sourcedir}/icons/hicolor/${sz}x${sz}/apps/jmultidisplay.png" \
        "%{buildroot}%{_datadir}/icons/hicolor/${sz}x${sz}/apps/jmultidisplay.png"
done
install -Dm644 "%{_sourcedir}/icons/hicolor/scalable/apps/jmultidisplay.svg" \
    "%{buildroot}%{_datadir}/icons/hicolor/scalable/apps/jmultidisplay.svg"

%post
udevadm control --reload-rules >/dev/null 2>&1 || :
udevadm trigger --subsystem-match=misc --sysname-match=uinput >/dev/null 2>&1 || :

%files
%license LICENSE THIRD_PARTY_LICENSES.md
%{_bindir}/jmultidisplay-host
%{_datadir}/applications/jmultidisplay.desktop
%{_udevrulesdir}/99-jmultidisplay-uinput.rules
%{_datadir}/icons/hicolor/*/apps/jmultidisplay.*
