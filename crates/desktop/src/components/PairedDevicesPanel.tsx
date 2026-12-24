import { useCallback, useEffect, useId, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Switch from "@radix-ui/react-switch";
import { toast } from "sonner";
import { Smartphone, Trash2, Pencil } from "lucide-react";
import { invoke } from "@/lib/ipc";
import type {
  PairedDevicePayload,
  PairedDevicePermissionsPayload,
  SessionHistoryPayload,
} from "@/bindings";

type PermissionKey = keyof PairedDevicePermissionsPayload;

const PERMISSIONS: Array<{ key: PermissionKey; label: string }> = [
  { key: "screen", label: "Screen" },
  { key: "control", label: "Control" },
  { key: "clipboard", label: "Clipboard" },
  { key: "notifications", label: "Notifications" },
  { key: "file_transfer", label: "File transfer" },
  { key: "audio", label: "Audio" },
];

function formatTimestamp(ms: number): string {
  return new Date(ms).toLocaleString();
}

function formatPrefs(device: PairedDevicePayload): string | null {
  const parts: string[] = [];
  if (device.preferred_resolution !== "auto") parts.push(device.preferred_resolution);
  if (device.preferred_bitrate_kbps > 0) {
    parts.push(`${Math.round(device.preferred_bitrate_kbps / 1000)} Mbps`);
  }
  if (device.preferred_codec !== "h264") parts.push(device.preferred_codec.toUpperCase());
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** Settings → Devices (#91): persistent paired-device registry, nickname
 *  editing, and forget/revoke with explicit confirmation. */
export function PairedDevicesPanel() {
  const [devices, setDevices] = useState<PairedDevicePayload[]>([]);
  const [history, setHistory] = useState<SessionHistoryPayload[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<PairedDevicePayload | null>(null);
  const [forgetting, setForgetting] = useState<PairedDevicePayload | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [savingPermissions, setSavingPermissions] = useState<string | null>(null);
  const nicknameId = useId();

  const refresh = useCallback(async () => {
    try {
      const [list, sessions] = await Promise.all([
        invoke("list_paired_devices"),
        invoke("list_session_history", { limit: 10 }),
      ]);
      setDevices(list);
      setHistory(sessions);
      setError(null);
    } catch (e) {
      console.error("paired devices:", e);
      setError("Couldn't load paired devices");
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const saveNickname = async () => {
    if (!renaming || busy) return;
    setBusy(true);
    try {
      await invoke("rename_paired_device", {
        fingerprint: renaming.fingerprint,
        nickname: draft,
      });
      setRenaming(null);
      await refresh();
      toast.success("Device renamed");
    } catch (e) {
      console.error("rename_paired_device:", e);
      toast.error("Couldn't rename the device");
    } finally {
      setBusy(false);
    }
  };

  const togglePermission = async (
    device: PairedDevicePayload,
    key: PermissionKey,
    checked: boolean,
  ) => {
    if (savingPermissions) return;
    setSavingPermissions(device.fingerprint);
    try {
      const permissions = { ...device.permissions, [key]: checked };
      const updated: PairedDevicePayload = await invoke(
        "set_paired_device_permissions",
        { fingerprint: device.fingerprint, permissions },
      );
      setDevices((list) =>
        list.map((item) =>
          item.fingerprint === device.fingerprint ? updated : item,
        ),
      );
    } catch (e) {
      console.error("set_paired_device_permissions:", e);
      toast.error("Couldn't update device permissions");
      await refresh();
    } finally {
      setSavingPermissions(null);
    }
  };

  const forget = async () => {
    if (!forgetting || busy) return;
    setBusy(true);
    try {
      await invoke("forget_paired_device", {
        fingerprint: forgetting.fingerprint,
      });
      setForgetting(null);
      await refresh();
      toast.success("Device forgotten — the next connection must verify the code again");
    } catch (e) {
      console.error("forget_paired_device:", e);
      toast.error("Couldn't forget the device");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-4">
      <h2 className="text-sm font-semibold">Devices</h2>
      <p className="rounded-lg border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-xs text-[rgb(var(--color-text-secondary))]">
        Paired devices are stored locally. Forgetting a device removes its
        keychain trust pin, so the next connection must verify the security
        code again. Session history stays on this computer.
      </p>

      {error && (
        <p role="alert" className="text-xs text-[rgb(var(--color-error))]">
          {error}
        </p>
      )}

      {devices.length === 0 ? (
        <p className="rounded-lg border border-[rgb(var(--color-border))] px-4 py-3 text-sm text-[rgb(var(--color-text-secondary))]">
          No paired devices yet. Pair a device over Wi-Fi LAN to see it here.
        </p>
      ) : (
        <ul className="space-y-2" aria-label="Paired devices">
          {devices.map((device) => {
            const prefs = formatPrefs(device);
            return (
              <li
                key={device.fingerprint}
                data-testid={`paired-device-${device.fingerprint}`}
                className="flex items-start gap-3 rounded-lg border border-[rgb(var(--color-border))] px-4 py-3"
              >
                <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-[rgb(var(--color-bg-tertiary))]">
                  <Smartphone
                    className="h-4 w-4 text-[rgb(var(--color-brand))]"
                    aria-hidden="true"
                  />
                </span>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-sm font-medium">
                      {device.nickname}
                    </span>
                    <span className="badge bg-[rgb(var(--color-bg-tertiary))] text-[10px] uppercase text-[rgb(var(--color-text-secondary))]">
                      {device.platform === "ios" ? "iOS" : "Android"}
                    </span>
                  </div>
                  <p className="mt-0.5 text-xs text-[rgb(var(--color-text-secondary))]">
                    Last seen {formatTimestamp(device.last_seen_at)}
                  </p>
                  {prefs && (
                    <p className="mt-0.5 text-xs text-[rgb(var(--color-text-secondary))]">
                      {prefs}
                    </p>
                  )}
                  <div
                    role="group"
                    aria-label={`Permissions for ${device.nickname}`}
                    className="mt-2 grid grid-cols-2 gap-x-4 gap-y-1 sm:grid-cols-3"
                  >
                    {PERMISSIONS.map(({ key, label }) => (
                      <label
                        key={key}
                        className="flex items-center justify-between gap-2 text-xs text-[rgb(var(--color-text-secondary))]"
                      >
                        <span>{label}</span>
                        <Switch.Root
                          checked={Boolean(device.permissions[key])}
                          disabled={savingPermissions !== null}
                          onCheckedChange={(checked) =>
                            void togglePermission(device, key, checked)
                          }
                          aria-label={`${label} for ${device.nickname}`}
                          className="relative h-5 w-9 shrink-0 rounded-full bg-[rgb(var(--color-bg-tertiary))] transition-colors data-[state=checked]:bg-[rgb(var(--color-brand))]"
                        >
                          <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
                        </Switch.Root>
                      </label>
                    ))}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    className="btn-secondary px-2.5 py-1.5 text-xs"
                    aria-label={`Rename ${device.nickname}`}
                    onClick={() => {
                      setRenaming(device);
                      setDraft(device.nickname);
                    }}
                  >
                    <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    className="btn-secondary px-2.5 py-1.5 text-xs"
                    aria-label={`Forget ${device.nickname}`}
                    onClick={() => setForgetting(device)}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <section className="space-y-2" aria-labelledby="session-history-heading">
        <h3 id="session-history-heading" className="text-sm font-semibold">
          Recent sessions
        </h3>
        {history.length === 0 ? (
          <p className="text-xs text-[rgb(var(--color-text-secondary))]">
            No sessions recorded yet.
          </p>
        ) : (
          <ul className="divide-y divide-[rgb(var(--color-border))] rounded-lg border border-[rgb(var(--color-border))]">
            {history.map((entry) => (
              <li
                key={entry.id}
                className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 text-xs"
              >
                <span className="font-mono text-[rgb(var(--color-text-secondary))]">
                  {entry.device_id}
                </span>
                <span className="text-[rgb(var(--color-text-secondary))]">
                  {entry.transport.toUpperCase()} ·{" "}
                  {formatTimestamp(entry.started_at)}
                  {entry.ended_at
                    ? ` · ${Math.max(1, Math.round((entry.ended_at - entry.started_at) / 1000))}s`
                    : " · in progress"}
                  {entry.disconnect_reason ? ` · ${entry.disconnect_reason}` : ""}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>

      <Dialog.Root
        open={renaming !== null}
        onOpenChange={(open) => {
          if (!open) setRenaming(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-[47] bg-[#14100d]/45 backdrop-blur-[8px]" />
          <Dialog.Content
            className="glass-popover fixed left-1/2 top-1/2 z-[47] w-[min(420px,calc(100vw_-_28px))] -translate-x-1/2 -translate-y-1/2 rounded-2xl p-5 focus:outline-none"
            aria-describedby="rename-device-hint"
          >
            <Dialog.Title className="text-base font-semibold">
              Rename device
            </Dialog.Title>
            <Dialog.Description
              id="rename-device-hint"
              className="mt-1 text-xs text-[rgb(var(--color-text-secondary))]"
            >
              The nickname is stored locally and shown in this list only.
            </Dialog.Description>
            <label htmlFor={nicknameId} className="mt-4 block text-xs font-medium">
              Nickname
            </label>
            <input
              id={nicknameId}
              value={draft}
              maxLength={64}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void saveNickname();
                }
              }}
              className="mt-1 w-full rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-sm"
              autoFocus
            />
            <div className="mt-4 flex justify-end gap-2">
              <Dialog.Close asChild>
                <button type="button" className="btn-secondary px-3 py-1.5 text-xs">
                  Cancel
                </button>
              </Dialog.Close>
              <button
                type="button"
                className="btn-primary px-3 py-1.5 text-xs"
                disabled={busy || draft.trim().length === 0}
                onClick={() => void saveNickname()}
              >
                Save nickname
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root
        open={forgetting !== null}
        onOpenChange={(open) => {
          if (!open) setForgetting(null);
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-[47] bg-[#14100d]/45 backdrop-blur-[8px]" />
          <Dialog.Content
            className="glass-popover fixed left-1/2 top-1/2 z-[47] w-[min(440px,calc(100vw_-_28px))] -translate-x-1/2 -translate-y-1/2 rounded-2xl p-5 focus:outline-none"
            aria-describedby="forget-device-hint"
          >
            <Dialog.Title className="text-base font-semibold">
              Forget {forgetting?.nickname ?? "device"}?
            </Dialog.Title>
            <Dialog.Description
              id="forget-device-hint"
              className="mt-1 text-xs text-[rgb(var(--color-text-secondary))]"
            >
              This removes the trust pin from the OS keychain. The next
              connection must verify the security code again. Session history
              stays on this computer.
            </Dialog.Description>
            <div className="mt-4 flex justify-end gap-2">
              <Dialog.Close asChild>
                <button type="button" className="btn-secondary px-3 py-1.5 text-xs">
                  Cancel
                </button>
              </Dialog.Close>
              <button
                type="button"
                className="btn-primary px-3 py-1.5 text-xs"
                disabled={busy}
                onClick={() => void forget()}
              >
                Forget device
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </div>
  );
}
