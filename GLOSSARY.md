# OpenMirror

Screen mirroring and control between a desktop **Host** and a phone, local-first and end-to-end encrypted, with one minimal window that is just the phone screen.

## Language

**Host**:
The desktop app that displays and controls a phone.
_Avoid_: server, master, controller

**Companion**:
The Android app on the phone that captures the screen and receives control input.
_Avoid_: server APK, agent

**Mirror Session**:
One live encrypted stream of phone screen video from a Companion to a Host, with optional control input back.
_Avoid_: connection, cast

**Link**:
The physical path carrying a Mirror Session — Wi-Fi (**LAN Link**) or USB (**USB Link**).
_Avoid_: channel, transport

**LAN Link**:
The Mirror Session path over the local network (Wi-Fi). Preferred when available.
_Avoid_: Wi-Fi mode, wireless ADB

**USB Link**:
The Mirror Session path over a USB cable, carried over **AOA** by default or **ADB** as fallback.
_Avoid_: cable mode

**AOA**:
Android Open Accessory mode: USB link requiring no developer options; the Companion opens automatically when the cable is plugged in.
_Avoid_: accessory mode (unqualified)

**ADB Link**:
The optional USB fallback that requires USB debugging on the phone.
_Avoid_: adb mode

**Pairing**:
The one-time exchange that binds a Host and a Companion: QR scan over LAN, or USB plug-in; confirmed by a 6-digit **SAS**.
_Avoid_: login, account setup

**SAS**:
The 6-digit short authentication string shown on both devices to confirm the pairing keys match.
_Avoid_: code, PIN

**Trust**:
Locally pinned keys for a paired Host/Companion pair. A trusted pair reconnects automatically.
_Avoid_: account, device registration

**Mirror View**:
The single Host window showing only the phone screen, with a hover-revealed **Floating Capsule**.
_Avoid_: canvas, stage

**Floating Capsule**:
The hover-revealed pill of mirror controls inside a Mirror View.
_Avoid_: control bar, toolbar, overlay

**Mirror Notification**:
A phone notification forwarded over a **Mirror Session** and shown transiently on the **Host**.
_Avoid_: push notification, popup, toast
