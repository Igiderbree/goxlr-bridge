# DIAGNOSE – GoXLR unter Windows ohne TC-Helicon-Treiber (Phase 1, rein lesend)

Stand: 2026-10-23. Es wurde nichts installiert, geändert oder deinstalliert.

## Geräte (VID 0x1220 = TC-Helicon, PID 0x8FE0 = GoXLR Full)

| Instanz-ID | Name | Dienst / INF | Status |
|---|---|---|---|
| `USB\VID_1220&PID_8FE0\6&289541A0&0&1` | USB-Verbundgerät | usbccgp / usb.inf | OK |
| `USB\VID_1220&PID_8FE0&MI_00\7&1253AE3A&0&0000` | GoXLR (Klasse MEDIA) | **usbaudio2** / usbaudio2.inf | **Fehler 10, CM_PROB_FAILED_START**, ProblemStatus `0xC0440025` |

- Hardware-IDs Parent: `USB\VID_1220&PID_8FE0&REV_0100`, `USB\VID_1220&PID_8FE0`
- Hardware-IDs MI_00: `USB\VID_1220&PID_8FE0&REV_0100&MI_00`, `USB\VID_1220&PID_8FE0&MI_00`
- Compatible-ID MI_00: `USB\Class_01&SubClass_00&Prot_20` (UAC2)
- Hängt an einem USB-2.0-Hub (`USB\VID_1A40&PID_0101\5&3a692ce1&0&1`), Port 1.

## Composite?

Ja, USB-Verbundgerät, aber es gibt nur **ein** Kind (MI_00). Eine Interface Association
(IAD) fasst alle drei Interfaces zu einer Funktion zusammen.

## Die „zwei unbekannten Geräte“

Gehören **nicht** zum GoXLR (kein USB). Es sind Systemgeräte mit Fehler 28
(CM_PROB_FAILED_INSTALL): `ACPI\INTC1070\2&DABA3FF&0` und `ACPI\INTC1056\2&DABA3FF&0`
(Intel-Plattformtreiber), dazu `PCI\VEN_14C3&DEV_0608…` (Netzwerkcontroller, MediaTek).

## Interface-Deskriptoren (Konfiguration 1, 378 Byte, via Hub-IOCTL gelesen)

| Interface | Alt | Klasse | Endpoints |
|---|---|---|---|
| 0 | 0 | 0x01 Audio, Sub 0x01 (AudioControl), Proto 0x20 (UAC2) | EP 0x81 IN, Interrupt, 6 B, Intervall 8 |
| 1 | 0 / 1 | 0x01 Audio, Sub 0x02 (AudioStreaming) | Alt 1: EP 0x08 OUT, Isochron (async), 280 B |
| 2 | 0 / 1 | 0x01 Audio, Sub 0x02 (AudioStreaming) | Alt 1: EP 0x88 IN, Isochron (Feedback-/Daten-EP, attr 0x25), 700 B |

Es gibt **kein Interface der Klasse 0xFF**. Eine zweite Konfiguration lässt sich nicht lesen
(Win32-Fehler 31), vermutlich existiert nur eine.

## Protokoll (goxlr-utility, `usb/src/device/libusb/device.rs`)

- Alle Befehle sind **Vendor-Control-Transfers auf EP0**, Empfänger = *Interface*, `wIndex` = 0,
  also adressiert an **Interface 0**: Befehl `OUT` request 2 (16-Byte-Header + Body), Antwort per
  `IN` request 3 (1040 B). Kein Bulk/Interrupt.
- Init (falls Probe `write_control(1,0,0)` mit Pipe-Fehler scheitert): `read_control(0,0,0,24)`,
  Class-OUT request 1, wValue 0x0100, wIndex 0x2900, Daten `80 BB 00 00` (48000 Hz), `reset()`.
- Button-/Fader-Status wird per Befehl `GetButtonStates` abgefragt (Polling).
- Unter Windows nutzt das Utility den TC-Helicon-Treiber (Verzeichnis `tusb`), nicht libusb.

## Befund / Konsequenzen

1. Der Windows-Standardtreiber `usbaudio2` ist bereits zugewiesen, startet aber nicht
   (Code 10). Vermutlich, weil das Gerät noch nicht per Vendor-Init „aufgeweckt“ wurde (Hypothese,
   nicht verifiziert).
2. Das Steuerungsprotokoll läuft über Interface 0, das ein **Audio-Interface** ist. Ein eigenes
   Vendor-Interface für WinUSB gibt es nicht. Das kollidiert mit der Regel „WinUSB nie auf
   Audio-Interfaces/ganzes Gerät“. Phase 3 braucht eine Entscheidung (siehe Bericht).
