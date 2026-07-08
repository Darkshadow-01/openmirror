# Bug Fix: USB Connection Failure After Permission Grant

## Overview
When connecting to an Android device via USB, the desktop app detects the phone and initiates connection. After the user grants screen recording permission on the phone, the connection fails to establish and no video frames are received.

## Current Behavior
1. Desktop detects phone via ADB
2. User clicks "Connect"
3. Phone shows permission dialog
4. User clicks "Start Now"
5. Desktop shows "Connecting to device..." indefinitely
6. No error messages displayed
7. Issue occurs 100% of the time over USB

## Expected Behavior
1. Desktop detects phone via ADB
2. User clicks "Connect"
3. Phone shows permission dialog
4. User clicks "Start Now"
5. MirrorService starts on phone
6. SocketServer listens on port 7100
7. Desktop receives video frames
8. Phone screen appears on desktop

## Root Cause Analysis
The connection flow involves multiple components:
- **Desktop**: `forward_port` → `start_raw_session` (retry loop)
- **Android**: PermissionActivity → MirrorService → SocketServer

Potential failure points:
1. MirrorService failing to start after permission grant
2. SocketServer not binding to port 7100
3. ADB port forwarding not working correctly
4. Race condition between port forward and service start

## Acceptance Criteria
- [ ] Identify root cause through logging/diagnostics
- [ ] Fix the connection failure
- [ ] Verify connection works 100% of the time over USB
- [ ] Add appropriate error handling/logging for future debugging

## Out of Scope
- WiFi connection issues
- iOS connection issues
- Performance optimization
