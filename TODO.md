# TODO — JMultiDisplay

Estado de tareas pendientes y backlog. El historial de funcionalidades ya completadas se resume en [CHANGELOG.md](CHANGELOG.md).

## Handoff activo: `hotfix/1.0.2` (validado en Windows, pendiente pruebas en Linux y release `v1.0.2`)

### Hecho y validado en Windows (incluyendo PC de tercero limpia)
- [x] **Helper autónomo `jmultidisplay-vdd.exe`** (`host/vdd-setup`, consola, `+crt-static` en `host/target-vdd`): solo importa 6 DLLs del SO (sin GStreamer ni `VCRUNTIME140.dll`), valida `MttVDD.inf` en UTF-16 LE / UTF-8 (`NTamd64`) y `MttVDD.dll` (`PE 0x8664`), crea `Root\MttVDD` de forma idempotente y verifica `CM_Get_DevNode_Status`.
- [x] **Fix de empaquetado x64 y MSI:** `release.yml` selecciona `VirtualDisplayDriver-x86.Driver.Only.zip` (`NTamd64`, evitando el driver ARM64 que se coló en `1.0.0`/`1.0.1`), `build-msi.ps1`/`build-portable.ps1` validan `NTamd64` + `0x8664`, `InstallMttVddDriver` corre `Before="InstallFinalize"`, `install-vdd.ps1` importa `SignPath` solo en `TrustedPublisher` (si `Status == Valid`) y loguea en `%ProgramData%\JMultiDisplay\vdd-install.log`.
- [x] **`workflow_dispatch` en `release.yml`:** permite generar artefactos de prueba desde rama sin publicar Release (`publish` restringido a `push` de tags `v*`).
- [x] **Activación y limpieza de monitor virtual en Windows:** `platform_windows.rs` usa el `DEVMODEW` enumerado por el driver + respaldo automático a `SetDisplayConfig(SDC_TOPOLOGY_EXTEND | SDC_APPLY)` si `ChangeDisplaySettingsExW` devuelve `-1`; `vdd_settings.default.xml` inicia en `<count>0</count>` y `Drop` resetea a `0` (`SETDISPLAYCOUNT 0` + `RELOAD_DRIVER`) para que el 2.º monitor solo exista durante la transmisión.
- [x] **Validado:** `clippy` (`0` warnings), `cargo test` (`31/31` en Windows) y prueba real en PC de tercero (instalación MSI, creación del VDD, conexión/transmisión y `<count>0</count>` bajo demanda OK).
- [x] Versiones ya en `1.0.2` (`host/app/Cargo.toml`, `host/protocol/Cargo.toml`, `host/vdd-setup/Cargo.toml`, `packaging/linux/jmultidisplay.spec`, `android/app/build.gradle.kts` con `versionCode = 4`).

### Pendiente en Linux antes de publicar `v1.0.2`
- [ ] En Linux, bajar la rama: `git fetch origin && git checkout hotfix/1.0.2`.
- [ ] Validar `cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings` y `cargo test --manifest-path host/Cargo.toml` en Linux.
- [ ] Probar en vivo en Linux: inicio/detención de transmisión, cierre con `X` vs botón *Ocultar*, y casilla *"Iniciar con el sistema (en bandeja)"* (`~/.config/autostart/jmultidisplay.desktop` + `--gui --minimized`).
- [ ] Actualizar `CHANGELOG.md` (sección `[1.0.2]`), `site/index.html` (enlaces `1.0.2`) y limpiar este bloque de handoff en `TODO.md`.
- [ ] **Seguir gate de CI (`.agent/rules/jmultidisplay-workflow.md`):** hacer merge `--no-ff` de `hotfix/1.0.2` → `develop`, hacer `git push -4 origin develop` y **esperar a que `CI` pase en verde** (Linux, Windows y Android).
- [ ] Solo con `CI` en verde en `develop`: merge `--no-ff` de `hotfix/1.0.2` → `main`, crear tag `v1.0.2` (`git tag -a v1.0.2 -m "Release v1.0.2"`) y subir `git push -4 origin main v1.0.2`.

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
- [ ] Soporte de presión de stylus (`ABS_PRESSURE` / `TOOL_PEN`).
- [ ] Revisar micro-tirones residuales en WiFi si aparecen en pruebas prolongadas con escritorio real.
- [ ] Paquete Flatpak / AppImage opcional para Linux.
