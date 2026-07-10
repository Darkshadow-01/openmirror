#!/usr/bin/env python3
"""
OpenMirror Python Client Example

Prerequisites:
    pip install grpcio grpcio-tools

Usage:
    python python-client.py
"""

import grpc
import openmirror_pb2
import openmirror_pb2_grpc


def main():
    channel = grpc.insecure_channel("localhost:50051")
    stub = openmirror_pb2_grpc.OpenMirrorStub(channel)

    # List devices
    print("Listing devices...")
    response = stub.ListDevices(openmirror_pb2.ListDevicesRequest())
    for device in response.devices:
        print(f"  {device.serial}: {device.model} ({device.transport})")

    if not response.devices:
        print("No devices found")
        return

    # Connect to first device
    device = response.devices[0]
    print(f"\nConnecting to {device.serial}...")
    response = stub.Connect(openmirror_pb2.ConnectRequest(
        serial=device.serial,
        transport=TRANSPORT_USB,
    ))
    print(f"  Session ID: {response.session_id}")

    # Get status
    print("\nGetting status...")
    response = stub.GetStatus(openmirror_pb2.GetStatusRequest(
        serial=device.serial,
    ))
    print(f"  Connected: {response.status.connected}")
    print(f"  Bytes received: {response.status.bytes_received}")
    print(f"  Latency: {response.status.latency_ms:.1f}ms")

    # Disconnect
    print("\nDisconnecting...")
    stub.Disconnect(openmirror_pb2.DisconnectRequest(serial=device.serial))
    print("Done!")


if __name__ == "__main__":
    main()
