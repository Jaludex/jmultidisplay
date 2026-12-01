# Evaluación técnica: Android Open Accessory (AOA) vs ADB y WiFi (F6)

Análisis de viabilidad para implementar transporte USB sin depuración USB (`adb`) mediante el protocolo **Android Open Accessory (AOA v1/v2)** frente al flujo actual (`adb reverse`) y la futura fase **F6 (WiFi local)**.

## 1. Arquitectura requerida por AOA

1. **Host (Linux / Windows):**
   - Enumeración USB en crudo (`libusb` / `nusb`), envío de peticiones de control `ACCESSORY_GET_PROTOCOL` (`51`), `ACCESSORY_SEND_STRING` (`52`: manufacturer, model, description, version, uri, serial) y `ACCESSORY_START` (`53`).
   - Re-enumeración del dispositivo con VID `0x18D1` y PID `0x2D00` / `0x2D01` (con ADB) y apertura de endpoints bulk IN/OUT para tunelizar el protocolo binario de `jmultidisplay` (actualmente TCP sobre loopback).
2. **Cliente Android:**
   - `IntentFilter` para `android.hardware.usb.action.USB_ACCESSORY_ATTACHED` + `res/xml/accessory_filter.xml`.
   - Lectura/escritura bloqueante sobre `ParcelFileDescriptor` (`UsbManager.openAccessory(accessory)`), adaptando el transporte actual basado en `Socket`.

## 2. Fricción de drivers, permisos y compatibilidad

| Plataforma | Requisito para AOA | Impacto para el usuario final |
| :--- | :--- | :--- |
| **Linux** | Regla `udev` para el VID del fabricante antes del switch **y** para `18d1:2d00..2d05` tras el switch, más permisos de usuario sobre `/dev/bus/usb/*`. | Requiere instalar reglas `udev` (aunque ya está previsto para `/dev/uinput` en F7); depende de `libusb` y puede chocar si `adb` o MTP reclaman la interfaz. |
| **Windows 10/11** | Windows **no** vincula `WinUSB` automáticamente a `VID_18D1&PID_2D00` en muchos dispositivos: requiere driver `.inf` firmado o **Zadig** (WinUSB), lo cual rompe o sustituye el driver ADB/MTP del fabricante si se aplica mal. | Fricción muy alta en instalación/soporte (riesgo de dejar el móvil sin MTP/ADB o requerir driver firmado WHQL en el MSI). |
| **Android (OEMs)** | El stack USB de algunos OEMs (incluidos tablets Fire OS / MediaTek antiguos o MIUI/HyperOS) presenta desconexiones o `ENODEV` tras `ACCESSORY_START`, y en Android `UsbManager` no permite `poll`/selección no bloqueante limpia sobre el FD del accesorio (exige cancelar cerrando el FD desde otro hilo). | Complejidad extra de depuración por fabricante y riesgo de regresiones en reconexión rápida (periodo de gracia de 5 s). |

## 3. Comparación con las alternativas actuales

- **ADB (`adb reverse`):** Cero drivers nuevos en Linux y Windows (el usuario solo activa Depuración USB una vez), latencia RTT medida de **1.46–4.35 ms**, ancho de banda USB completo y depuración trivial (`logcat`, `screencap`).
- **WiFi local (F6 — mDNS + TLS + FEC/RTP):** Elimina por completo la necesidad de activar Depuración USB y permite uso sin cables para usuarios finales no técnicos.

## 4. Recomendación

**No implementar AOA en F5; descartar o diferir indefinidamente.**

- Para usuarios técnicos o con cable, `adb reverse` ofrece la mejor latencia y estabilidad multiplataforma sin mantener drivers USB propios ni infs firmados en Windows.
- Para eliminar el requisito de Depuración USB de cara al usuario final (F7), **F6 (WiFi local con QR/PIN + TLS)** resuelve el problema sin cables ni conflictos de drivers WinUSB/OEM, con un retorno de inversión mucho mayor que AOA.
- En caso de retomarse en el futuro como último recurso para USB sin ADB en Linux, el camino mínimo sería encapsular el transporte detrás de un trait `StreamTransport` en `host/app` y usar `nusb` (puro Rust) únicamente para Linux, evitando soporte WinUSB/Zadig en Windows.
