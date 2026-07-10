#!/usr/bin/env node
/**
 * OpenMirror Node.js Client Example
 *
 * Prerequisites:
 *     npm install @grpc/grpc-js @grpc/proto-loader
 *
 * Usage:
 *     node node-client.js
 */

const grpc = require("@grpc/grpc-js");
const protoLoader = require("@grpc/proto-loader");

const PROTO_PATH = "./openmirror.proto";

const packageDefinition = protoLoader.loadSync(PROTO_PATH, {
  keepCase: true,
  longs: String,
  enums: String,
  defaults: true,
  oneofs: true,
});

const openmirror = grpc.loadPackageDefinition(packageDefinition).openmirror;

async function main() {
  const client = new openmirror.OpenMirror(
    "localhost:50051",
    grpc.credentials.createInsecure()
  );

  // List devices
  console.log("Listing devices...");
  const listResponse = await new Promise((resolve, reject) => {
    client.ListDevices({}, (err, response) => {
      if (err) reject(err);
      else resolve(response);
    });
  });

  for (const device of listResponse.devices) {
    console.log(`  ${device.serial}: ${device.model} (${device.transport})`);
  }

  if (listResponse.devices.length === 0) {
    console.log("No devices found");
    return;
  }

  // Connect to first device
  const device = listResponse.devices[0];
  console.log(`\nConnecting to ${device.serial}...`);
  const connectResponse = await new Promise((resolve, reject) => {
    client.Connect(
      { serial: device.serial, transport: "TRANSPORT_USB" },
      (err, response) => {
        if (err) reject(err);
        else resolve(response);
      }
    );
  });
  console.log(`  Session ID: ${connectResponse.session_id}`);

  // Get status
  console.log("\nGetting status...");
  const statusResponse = await new Promise((resolve, reject) => {
    client.GetStatus({ serial: device.serial }, (err, response) => {
      if (err) reject(err);
      else resolve(response);
    });
  });
  console.log(`  Connected: ${statusResponse.status.connected}`);
  console.log(`  Bytes received: ${statusResponse.status.bytes_received}`);
  console.log(`  Latency: ${statusResponse.status.latency_ms.toFixed(1)}ms`);

  // Disconnect
  console.log("\nDisconnecting...");
  await new Promise((resolve, reject) => {
    client.Disconnect({ serial: device.serial }, (err, response) => {
      if (err) reject(err);
      else resolve(response);
    });
  });
  console.log("Done!");
}

main().catch(console.error);
