# TODO — JMultiDisplay

Estado de tareas pendientes y backlog. El historial de funcionalidades ya completadas se resume en [CHANGELOG.md](CHANGELOG.md).

## Checklist final para publicar `v1.0.0`

- [x] Host Rust (`1.0.0`) validado en Linux (`24/24` tests, `0` warnings) y Windows (`25/25` tests, `0` warnings, icono `winresource` y bandeja).
- [x] Cliente Android (`1.0.0`, `versionCode = 2`) validado (`./gradlew test assembleDebug`) y APK nombrado `JMultiDisplay-<version>-android.apk`.
- [x] Instaladores y portables listos: Windows `.msi` + `.zip`, Linux `.rpm` + `.tar.gz`, Android `.apk`.
- [x] CI/CD en GitHub Actions (`.github/workflows/ci.yml`, `release.yml`, `pages.yml`) y secrets de firma Android configurados.
- [x] Documentación bilingüe (`README.md`, `README.es.md`, `docs/en/`, `docs/es/`), licencias (`LICENSE`, `THIRD_PARTY_LICENSES.md`), `CHANGELOG.md` y web en `site/`.
- [x] Merge final `develop` → `main` y activar **Settings → Pages → Source: GitHub Actions**.
- [x] Crear y publicar tag `v1.0.0` (`git tag -a v1.0.0 -m "Release v1.0.0" && git push origin v1.0.0`) y verificar los artefactos generados por `release.yml`.

## Backlog opcional (post-1.0.0)

### Pruebas en hardware y compositores adicionales
- [ ] Linux VA-API (`vah264enc` / `vaapih265enc` con RPM Fusion en Intel/AMD) y QuickSync (`qsvh264enc`).
- [ ] Windows AMD AMF (`amfh264enc`) y QuickSync (`qsvh264enc`) con captura real de escritorio.
- [ ] Captura real de escritorio con respaldo por software (`openh264enc`).
- [ ] Validación en vivo bajo sesiones X11 (`xrandr`/`evdi`), GNOME Wayland, Sway y Hyprland (actualmente cubiertos por tests unitarios; verificado en vivo en KDE Wayland).

### Mejoras opcionales
- [ ] Sistema de logs de ejecución persistentes (activable desde la app) para diagnosticar errores de sesión, VDD y GStreamer sin que se pierdan al reconectar.
- [ ] Detección de fallos del driver VDD (p. ej. Código 43) y actualización/reparación asistida desde la app (con UAC).
- [ ] Soporte de presión de stylus (`ABS_PRESSURE` / `TOOL_PEN`).
- [ ] Revisar micro-tirones residuales en WiFi si aparecen en pruebas prolongadas con escritorio real.
- [ ] Paquete Flatpak / AppImage opcional para Linux.
