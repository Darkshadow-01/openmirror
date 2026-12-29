import { useCallback, useEffect, useId, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as Switch from "@radix-ui/react-switch";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { Smartphone, Trash2, Pencil, SlidersHorizontal } from "lucide-react";
import { invoke } from "@/lib/ipc";
import type {
  PairedDevicePayload,
  PairedDevicePermissionsPayload,
  SessionHistoryPayload,
  VideoCapabilitiesPayload,
  VideoCodecSupportPayload,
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

const CODECS = ["h264", "h265"] as const;
type Codec = (typeof CODECS)[number];

function codecLabel(codec: string): string {
  return codec === "h265" ? "H.265" : "H.264";
}

function errorMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function formatTimestamp(ms: number): string {
  return new Date(ms).toLocaleString();
}

function formatPrefs(device: PairedDevicePayload): string | null {
  const parts: string[] = [device.preferred_codec.toUpperCase()];
  if (device.preferred_max_size > 0) parts.push(`max ${device.preferred_max_size}px`);
  parts.push(`${device.preferred_max_fps} fps`);
  parts.push(`${Math.round(device.preferred_bitrate_kbps / 1000)} Mbps`);
  return parts.length > 0 ? parts.join(" · ") : null;
}

function supportsSummary(support: VideoCodecSupportPayload): string {
  return `${codecLabel(support.codec)} up to ${support.maxWidth}×${support.maxHeight}, ${support.maxFps} fps, ${Math.round(support.minBitrateKbps / 1000)}–${Math.round(support.maxBitrateKbps / 1000)} Mbps`;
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
  const [capabilities, setCapabilities] = useState<
    Record<string, VideoCapabilitiesPayload>
  >({});
  const [editing, setEditing] = useState<PairedDevicePayload | null>(null);
  const [editCodec, setEditCodec] = useState<Codec>("h264");
  const [editMaxSize, setEditMaxSize] = useState("");
  const [editMaxFps, setEditMaxFps] = useState("");
  const [editBitrate, setEditBitrate] = useState("");
  const [editError, setEditError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [savingPermissions, setSavingPermissions] = useState<string | null>(null);
  const nicknameId = useId();
  const codecHintId = useId();

  const refresh = useCallback(async () => {
    try {
      const [list, sessions] = await Promise.all([
        invoke("list_paired_devices"),
        invoke("list_session_history", { limit: 10 }),
      ]);
      const capPairs = await Promise.all(
        list.map(async (device) => {
          try {
            const caps = await invoke("get_device_video_capabilities", {
              fingerprint: device.fingerprint,
            });
            return caps ? ([device.fingerprint, caps] as const) : null;
          } catch {
            return null;
          }
        }),
      );
      setDevices(list);
      setHistory(sessions);
      setCapabilities(Object.fromEntries(capPairs.filter((p) => p !== null)));
      setError(null);
    } catch (e) {
      console.error("paired devices:", e);
      setError("Couldn't load paired devices");
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    const unlisten = listen<VideoCapabilitiesPayload>(
      "session:video-capabilities",
      (event) => {
        const fingerprint = event.payload?.fingerprint;
        if (!fingerprint) return;
        setCapabilities((prev) => ({
          ...prev,
          [fingerprint]: event.payload,
        }));
      },
    );
    return () => {
      void unlisten.then((off) => off());
    };
  }, []);

  const openPrefsEditor = (device: PairedDevicePayload) => {
    const caps = capabilities[device.fingerprint] ?? null;
    let codec: Codec =
      device.preferred_codec === "h265" ? "h265" : "h264";
    if (caps && caps.codecs.length > 0 && !caps.codecs.some((c) => c.codec === codec)) {
      codec = caps.codecs[0].codec === "h265" ? "h265" : "h264";
    }
    setEditing(device);
    setEditCodec(codec);
    setEditMaxSize(String(device.preferred_max_size));
    setEditMaxFps(String(device.preferred_max_fps));
    setEditBitrate(String(device.preferred_bitrate_kbps));
    setEditError(null);
  };

  const savePrefs = async () => {
    if (!editing || busy) return;
    const caps = capabilities[editing.fingerprint] ?? null;
    const support = caps?.codecs.find((c) => c.codec === editCodec);
    const maxSize = Number(editMaxSize);
    const maxFps = Number(editMaxFps);
    const bitrate = Number(editBitrate);
    if (!Number.isInteger(maxSize) || maxSize < 0 || !Number.isInteger(maxFps) || !Number.isInteger(bitrate)) {
      setEditError("Enter whole numbers for max size, FPS and bitrate.");
      return;
    }
    if (maxSize !== 0 && (maxSize < 64 || maxSize > 8192)) {
      setEditError("Max size must be 0 (native) or 64–8192 px.");
      return;
    }
    if (maxFps < 1 || maxFps > 120) {
      setEditError("Max FPS must be between 1 and 120.");
      return;
    }
    if (bitrate < 1000 || bitrate > 25000) {
      setEditError("Bitrate must be between 1,000 and 25,000 kbps.");
      return;
    }
    if (caps) {
      if (!support) {
        setEditError(
          caps.codecs.length === 0
            ? "This device reported no supported video encoder."
            : `${codecLabel(editCodec)} is not supported by this device.`,
        );
        return;
      }
      if (maxFps > support.maxFps) {
        setEditError(`This device supports up to ${support.maxFps} FPS.`);
        return;
      }
      if (bitrate < support.minBitrateKbps || bitrate > support.maxBitrateKbps) {
        setEditError(
          `This device supports ${support.minBitrateKbps}–${support.maxBitrateKbps} kbps.`,
        );
        return;
      }
      if (
        maxSize !== 0 &&
        maxSize > Math.max(support.maxWidth, support.maxHeight)
      ) {
        setEditError(
          `Max size exceeds this device's ${Math.max(support.maxWidth, support.maxHeight)} px encoder limit.`,
        );
        return;
      }
    }
    setBusy(true);
    setEditError(null);
    try {
      await invoke("set_paired_device_prefs", {
        fingerprint: editing.fingerprint,
        codec: editCodec,
        maxSize,
        maxFps,
        bitrateKbps: bitrate,
      });
      setEditing(null);
      await refresh();
      toast.success("Video settings saved");
    } catch (e) {
      console.error("set_paired_device_prefs:", e);
      setEditError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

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

  const editingCaps = editing
    ? (capabilities[editing.fingerprint] ?? null)
    : null;
  const editingSupport =
    editingCaps?.codecs.find((c) => c.codec === editCodec) ?? null;
  const editBlocked = editingCaps !== null && editingSupport === null;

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
                    aria-label={`Edit video settings for ${device.nickname}`}
                    onClick={() => openPrefsEditor(device)}
                  >
                    <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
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
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setEditing(null);
            setEditError(null);
          }
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-[47] bg-[#14100d]/45 backdrop-blur-[8px]" />
          <Dialog.Content
            className="glass-popover fixed left-1/2 top-1/2 z-[47] w-[min(460px,calc(100vw_-_28px))] max-h-[85vh] -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-2xl p-5 focus:outline-none"
            aria-describedby="video-prefs-hint"
          >
            <Dialog.Title className="text-base font-semibold">
              Video quality for {editing?.nickname ?? "device"}
            </Dialog.Title>
            <Dialog.Description
              id="video-prefs-hint"
              className="mt-1 text-xs text-[rgb(var(--color-text-secondary))]"
            >
              Saved locally per device and applied when this device connects
              over USB or Wi-Fi LAN.
            </Dialog.Description>

            {editingCaps ? (
              <div
                id={codecHintId}
                className="mt-4 rounded-lg border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-xs text-[rgb(var(--color-text-secondary))]"
              >
                {editingCaps.codecs.length > 0 ? (
                  <>
                    <p className="font-medium text-[rgb(var(--color-text))]">
                      Device-reported support
                    </p>
                    <ul className="mt-1 space-y-0.5">
                      {editingCaps.codecs.map((support) => (
                        <li key={support.codec}>{supportsSummary(support)}</li>
                      ))}
                    </ul>
                    {CODECS.filter(
                      (c) => !editingCaps.codecs.some((s) => s.codec === c),
                    ).map((codec) => (
                      <p key={codec} className="mt-1">
                        {codecLabel(codec)} is disabled because this device did
                        not advertise a {codecLabel(codec)} encoder.
                      </p>
                    ))}
                  </>
                ) : (
                  <p>This device reported no supported video encoder.</p>
                )}
              </div>
            ) : (
              <p className="mt-4 rounded-lg border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-xs text-[rgb(var(--color-text-secondary))]">
                This device has not reported its video capabilities yet. Values
                are validated against the protocol now and negotiated into the
                device encoder when it connects.
              </p>
            )}

            <fieldset className="mt-4">
              <legend className="text-xs font-medium">Preferred codec</legend>
              <div
                role="group"
                aria-label="Preferred codec"
                className="mt-1 flex gap-2"
              >
                {CODECS.map((codec) => {
                  const unsupported =
                    editingCaps !== null &&
                    !editingCaps.codecs.some((c) => c.codec === codec);
                  return (
                    <button
                      key={codec}
                      type="button"
                      aria-pressed={editCodec === codec}
                      disabled={unsupported}
                      title={
                        unsupported
                          ? `${codecLabel(codec)} is not supported by this device`
                          : undefined
                      }
                      className={
                        editCodec === codec
                          ? "btn-primary px-3 py-1.5 text-xs"
                          : "btn-secondary px-3 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-40"
                      }
                      onClick={() => setEditCodec(codec)}
                    >
                      {codecLabel(codec)}
                      {unsupported ? " (unsupported)" : ""}
                    </button>
                  );
                })}
              </div>
            </fieldset>

            {editBlocked && (
              <p className="mt-2 text-xs text-[rgb(var(--color-error))]">
                {codecLabel(editCodec)} cannot be applied to this device.
                Choose a supported codec.
              </p>
            )}

            <div className="mt-4 grid grid-cols-1 gap-3 sm:grid-cols-3">
              <label className="block text-xs font-medium">
                Max size (px)
                <input
                  type="number"
                  aria-label="Max size (px)"
                  value={editMaxSize}
                  min={0}
                  disabled={editBlocked}
                  onChange={(e) => setEditMaxSize(e.target.value)}
                  className="mt-1 w-full rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2 py-1.5 text-sm disabled:opacity-40"
                />
                <span className="mt-1 block font-normal text-[rgb(var(--color-text-secondary))]">
                  {editingSupport
                    ? `0 = native; up to ${Math.max(editingSupport.maxWidth, editingSupport.maxHeight)}px`
                    : "0 = native"}
                </span>
              </label>
              <label className="block text-xs font-medium">
                Max FPS
                <input
                  type="number"
                  aria-label="Max FPS"
                  value={editMaxFps}
                  min={1}
                  max={editingSupport?.maxFps ?? 120}
                  disabled={editBlocked}
                  onChange={(e) => setEditMaxFps(e.target.value)}
                  className="mt-1 w-full rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2 py-1.5 text-sm disabled:opacity-40"
                />
                <span className="mt-1 block font-normal text-[rgb(var(--color-text-secondary))]">
                  {editingSupport
                    ? `Device up to ${editingSupport.maxFps} fps`
                    : "1–120 fps"}
                </span>
              </label>
              <label className="block text-xs font-medium">
                Bitrate (kbps)
                <input
                  type="number"
                  aria-label="Bitrate (kbps)"
                  value={editBitrate}
                  min={editingSupport?.minBitrateKbps ?? 1000}
                  max={editingSupport?.maxBitrateKbps ?? 25000}
                  disabled={editBlocked}
                  onChange={(e) => setEditBitrate(e.target.value)}
                  className="mt-1 w-full rounded-md border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2 py-1.5 text-sm disabled:opacity-40"
                />
                <span className="mt-1 block font-normal text-[rgb(var(--color-text-secondary))]">
                  {editingSupport
                    ? `${editingSupport.minBitrateKbps}–${editingSupport.maxBitrateKbps} kbps`
                    : "1,000–25,000 kbps"}
                </span>
              </label>
            </div>

            {editError && (
              <p
                role="alert"
                className="mt-3 text-xs text-[rgb(var(--color-error))]"
              >
                {editError}
              </p>
            )}

            <div className="mt-4 flex justify-end gap-2">
              <Dialog.Close asChild>
                <button type="button" className="btn-secondary px-3 py-1.5 text-xs">
                  Cancel
                </button>
              </Dialog.Close>
              <button
                type="button"
                className="btn-primary px-3 py-1.5 text-xs"
                disabled={busy || editBlocked}
                onClick={() => void savePrefs()}
              >
                Save video settings
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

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
