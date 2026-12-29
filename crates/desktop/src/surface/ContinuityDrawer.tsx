import { useEffect, useState, useRef } from "react";
import {
  Bell,
  Clipboard,
  Wifi,
  Volume2,
  VolumeX,
  Trash2,
  Copy,
  Send,
  X,
  Plus,
  Pause,
  Play,
} from "lucide-react";
import * as Tabs from "@radix-ui/react-tabs";
import { toast } from "sonner";
import { invoke } from "@/lib/ipc";
import { parseLanAddress, sha256TextHex, useContinuityStore } from "@/stores/continuityStore";
import { useSettingsStore } from "@/stores/settingsStore";
import type {
  AudioOutputDevice,
  LanEndpointPayload,
  LanPairingPayload,
  NotificationPermissionStatus,
} from "@/types/continuity";
import { usePopoverAnchor, usePopoverDismiss } from "./usePopover";
import { CONTINUITY_DRAWER_ID } from "./overlayIds";

interface ContinuityDrawerProps {
  onClose: () => void;
}

type DrawerTab = "notifications" | "clipboard" | "lan";

const HANDOFF_LABEL: Record<string, string> = {
  idle: "Waiting for device",
  usb_active: "USB active (low latency)",
  lan_fallback: "Wi-Fi LAN fallback active",
  promoting_usb: "Promoting to USB…",
  reconnecting_lan: "Reconnecting over LAN…",
};

const NOTIFICATION_STATUSES: NotificationPermissionStatus[] = [
  "default",
  "granted",
  "denied",
  "unsupported",
];

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function ContinuityDrawer({ onClose }: ContinuityDrawerProps) {
  const [tab, setTab] = useState<DrawerTab>("notifications");
  const [addressInput, setAddressInput] = useState("");
  const [labelInput, setLabelInput] = useState("");
  const [endpointError, setEndpointError] = useState<string | null>(null);
  const [replyDrafts, setReplyDrafts] = useState<Record<string, string>>({});
  const [audioDevices, setAudioDevices] = useState<AudioOutputDevice[]>([]);
  const [discoveredEndpoints, setDiscoveredEndpoints] = useState<LanEndpointPayload[]>([]);
  const [discovering, setDiscovering] = useState(false);
  const [discoverError, setDiscoverError] = useState<string | null>(null);
  const [savedLoading, setSavedLoading] = useState(false);
  const [savedError, setSavedError] = useState<string | null>(null);
  const [savingFingerprint, setSavingFingerprint] = useState<string | null>(null);
  const [deletingFingerprint, setDeletingFingerprint] = useState<string | null>(null);
  const [pairing, setPairing] = useState(false);
  const [pendingPair, setPendingPair] = useState<LanPairingPayload | null>(null);
  const [pairActionPending, setPairActionPending] = useState(false);

  const popRef = useRef<HTMLDivElement>(null);
  const left = usePopoverAnchor("continuity", 360);
  usePopoverDismiss(popRef, onClose);

  const settings = useSettingsStore();
  const {
    savedEndpoints,
    handoffState,
    lastRttMs,
    notifications,
    notificationPermission,
    clipboardEntries,
    loadSavedEndpoints,
    saveEndpoint,
    removeEndpoint,
    setNotificationPermission,
    markNotificationRead,
    dismissNotification,
    clearNotifications,
    recordClipboard,
    clearClipboard,
  } = useContinuityStore();
  const audioAvailable = settings.capabilities.audio;

  useEffect(() => {
    if (!audioAvailable) {
      setAudioDevices([]);
      return;
    }
    let cancelled = false;
    invoke("list_audio_output_devices")
      .then((devices) => {
        if (!cancelled) setAudioDevices(devices);
      })
      .catch((err) => {
        console.warn("list_audio_output_devices failed:", err);
        if (!cancelled) setAudioDevices([]);
      });
    return () => {
      cancelled = true;
    };
  }, [audioAvailable]);

  useEffect(() => {
    if (!settings.capabilities.lan) return;
    let cancelled = false;
    setSavedLoading(true);
    setSavedError(null);
    loadSavedEndpoints()
      .catch((err) => {
        if (!cancelled) setSavedError(errorMessage(err));
      })
      .finally(() => {
        if (!cancelled) setSavedLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [settings.capabilities.lan, loadSavedEndpoints]);

  const handleRequestNotifications = async () => {
    if (!settings.capabilities.notifications) {
      toast.info("Notification mirroring is not available in this build.");
      return;
    }
    try {
      const status = await invoke("request_notification_permission");
      if (NOTIFICATION_STATUSES.includes(status as NotificationPermissionStatus)) {
        const next = status as NotificationPermissionStatus;
        setNotificationPermission(next);
        if (next === "granted") toast.success("Desktop notifications enabled");
        else if (next === "denied") toast.error("Desktop notifications were denied.");
        else if (next === "unsupported")
          toast.error("No desktop notification service is available.");
      } else {
        setNotificationPermission("unsupported");
        toast.error("Unexpected notification permission status.");
      }
    } catch (err) {
      setNotificationPermission("unsupported");
      toast.error(errorMessage(err) || "Could not request notification permission");
    }
  };

  const handleSyncLocalClipboard = async () => {
    if (!settings.capabilities.clipboardSync) {
      toast.info("Clipboard sync is not available in this build.");
      return;
    }
    if (!settings.clipboardSync || settings.clipboardPaused) {
      toast.info("Clipboard sync is paused. Resume it first.");
      return;
    }
    let text: string;
    try {
      text = await invoke("read_clipboard_text");
    } catch (err) {
      toast.error(errorMessage(err) || "Could not read the OS clipboard");
      return;
    }
    if (!text.trim()) {
      toast.info("Clipboard is empty.");
      return;
    }
    try {
      const res = await recordClipboard(text, "local");
      if (res === "duplicate") {
        toast.info("Already synced (SHA-256 matched)");
        return;
      }
      const sha256 = await sha256TextHex(text);
      await invoke("sync_clipboard", { text, sha256 });
      toast.success("Clipboard sent over encrypted LAN");
    } catch (err) {
      toast.error(errorMessage(err) || "Could not sync clipboard");
    }
  };

  const handleCopyBack = async (text: string) => {
    try {
      await invoke("write_clipboard_text", { text });
      toast.success("Copied to clipboard");
    } catch (err) {
      toast.error(errorMessage(err) || "Could not write to clipboard");
    }
  };

  const handleDiscoverEndpoints = async () => {
    if (!settings.capabilities.lan) return;
    setDiscovering(true);
    setDiscoverError(null);
    try {
      const endpoints = await invoke("discover_lan_devices", { timeoutMs: 1500 });
      setDiscoveredEndpoints(endpoints);
      if (endpoints.length === 0) toast.info("No LAN devices found.");
    } catch (err) {
      const message = errorMessage(err);
      setDiscoverError(message);
      toast.error(message || "LAN discovery failed");
    } finally {
      setDiscovering(false);
    }
  };

  const handleSaveEndpoint = async (endpoint: LanEndpointPayload) => {
    setSavingFingerprint(endpoint.fingerprint);
    try {
      await saveEndpoint(endpoint);
      toast.success(`Saved ${endpoint.label}`);
    } catch (err) {
      toast.error(errorMessage(err) || "Could not save LAN endpoint");
    } finally {
      setSavingFingerprint(null);
    }
  };

  const handleDeleteEndpoint = async (endpoint: LanEndpointPayload) => {
    setDeletingFingerprint(endpoint.fingerprint);
    try {
      await removeEndpoint(endpoint.fingerprint);
      toast.success(`Deleted ${endpoint.label}`);
    } catch (err) {
      toast.error(errorMessage(err) || "Could not delete LAN endpoint");
    } finally {
      setDeletingFingerprint(null);
    }
  };

  const handlePairEndpoint = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!settings.capabilities.lan) return;
    const parsed = parseLanAddress(addressInput);
    if (!parsed) {
      setEndpointError("Enter a valid host or IP (optional :port).");
      return;
    }
    setEndpointError(null);
    setPairing(true);
    try {
      const result = await invoke("pair_lan_device", {
        host: parsed.host,
        port: parsed.port,
        label: labelInput.trim() || null,
      });
      setAddressInput("");
      setLabelInput("");
      if (result.trusted) {
        toast.success(`Connected to ${result.label}`);
      } else {
        setPendingPair(result);
      }
    } catch (err) {
      setEndpointError(errorMessage(err) || "Could not pair LAN device");
    } finally {
      setPairing(false);
    }
  };

  const handleVerifyPair = async () => {
    if (!pendingPair) return;
    setPairActionPending(true);
    try {
      await invoke("verify_fingerprint");
      toast.success(`Verified ${pendingPair.label}`);
      setPendingPair(null);
    } catch (err) {
      toast.error(errorMessage(err) || "Could not verify LAN device");
    } finally {
      setPairActionPending(false);
    }
  };

  const handleRejectPair = async () => {
    if (!pendingPair) return;
    setPairActionPending(true);
    try {
      await invoke("reject_fingerprint", { serial: pendingPair.fingerprint });
      toast.info(`Rejected ${pendingPair.label}`);
      setPendingPair(null);
    } catch (err) {
      toast.error(errorMessage(err) || "Could not reject LAN device");
    } finally {
      setPairActionPending(false);
    }
  };

  const handleQuickReply = async (id: string) => {
    const draft = (replyDrafts[id] ?? "").trim();
    if (!draft) return;
    if (!settings.capabilities.notifications) {
      toast.info("Notification replies are not available in this build.");
      return;
    }
    const numericId = Number(id);
    if (!Number.isSafeInteger(numericId) || numericId < 0) {
      toast.error("This notification cannot be replied to.");
      return;
    }
    try {
      await invoke("send_notification_reply", { id: numericId, text: draft });
      markNotificationRead(id);
      setReplyDrafts((prev) => ({ ...prev, [id]: "" }));
      toast.success("Reply sent over encrypted LAN");
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      toast.error(message || "Could not send reply");
    }
  };

  return (
    <div
      ref={popRef}
      id={CONTINUITY_DRAWER_ID}
      role="dialog"
      aria-label="Continuity hub"
      tabIndex={-1}
      style={{ left }}
      className="glass-popover pointer-events-auto absolute top-[calc(100%_+_10px)] z-[50] w-[360px] max-w-[calc(100vw_-_24px)] origin-top animate-scale-in rounded-2xl p-3 outline-none"
    >
      <div className="mb-2 flex items-center justify-between gap-2 px-1">
        <span className="text-xs font-semibold tracking-tight text-[rgb(var(--color-text))]">
          Continuity
        </span>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close continuity hub"
          className="rounded-md p-1 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <Tabs.Root value={tab} onValueChange={(v) => setTab(v as DrawerTab)}>
        <Tabs.List className="mb-3 grid grid-cols-3 gap-1 rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] p-1">
          <Tabs.Trigger
            value="notifications"
            className="inline-flex items-center justify-center gap-1.5 rounded-lg px-2 py-1.5 text-[11px] font-medium text-[rgb(var(--color-text-secondary))] transition-colors data-[state=active]:bg-[rgb(var(--color-bg-secondary))] data-[state=active]:text-[rgb(var(--color-text))] data-[state=active]:shadow-sm"
          >
            <Bell className="h-3 w-3" aria-hidden="true" />
            <span>Alerts</span>
          </Tabs.Trigger>
          <Tabs.Trigger
            value="clipboard"
            className="inline-flex items-center justify-center gap-1.5 rounded-lg px-2 py-1.5 text-[11px] font-medium text-[rgb(var(--color-text-secondary))] transition-colors data-[state=active]:bg-[rgb(var(--color-bg-secondary))] data-[state=active]:text-[rgb(var(--color-text))] data-[state=active]:shadow-sm"
          >
            <Clipboard className="h-3 w-3" aria-hidden="true" />
            <span>Clipboard</span>
          </Tabs.Trigger>
          <Tabs.Trigger
            value="lan"
            className="inline-flex items-center justify-center gap-1.5 rounded-lg px-2 py-1.5 text-[11px] font-medium text-[rgb(var(--color-text-secondary))] transition-colors data-[state=active]:bg-[rgb(var(--color-bg-secondary))] data-[state=active]:text-[rgb(var(--color-text))] data-[state=active]:shadow-sm"
          >
            <Wifi className="h-3 w-3" aria-hidden="true" />
            <span>LAN &amp; Audio</span>
          </Tabs.Trigger>
        </Tabs.List>

        <Tabs.Content value="notifications" className="space-y-2.5 focus:outline-none">
          <div className="flex items-center justify-between gap-2 rounded-xl border border-[rgb(var(--color-border))] px-3 py-2">
            <span className="text-xs text-[rgb(var(--color-text-secondary))]">
              Desktop alerts:{" "}
              <strong className="font-medium text-[rgb(var(--color-text))]">
                {notificationPermission === "granted"
                  ? "Allowed"
                  : notificationPermission === "denied"
                    ? "Blocked"
                    : notificationPermission === "unsupported"
                      ? "Unavailable"
                      : "Not enabled"}
              </strong>
            </span>
            {notificationPermission === "default" && (
              <button
                type="button"
                onClick={() => void handleRequestNotifications()}
                className="btn-secondary px-2.5 py-1 text-[11px]"
              >
                Enable
              </button>
            )}
          </div>
          <p className="px-1 text-[10px] text-[rgb(var(--color-text-secondary))]">
            Native notifications have no OS quick-reply action; replies are sent from this hub over encrypted LAN.
          </p>

          {!settings.capabilities.notifications && (
            <p className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-[11px] text-[rgb(var(--color-text-secondary))]">
              Notification mirroring is not available in this build.
            </p>
          )}

          {notifications.length === 0 ? (
            <div className="rounded-xl border border-dashed border-[rgb(var(--color-border))] px-3 py-5 text-center">
              <p className="text-xs font-medium text-[rgb(var(--color-text))]">
                No mirrored notifications
              </p>
              <p className="mt-1 text-[11px] text-[rgb(var(--color-text-secondary))]">
                Notifications forwarded from paired devices appear here in memory only.
              </p>
            </div>
          ) : (
            <>
              <div className="flex justify-end">
                <button
                  type="button"
                  onClick={clearNotifications}
                  className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
                >
                  <Trash2 className="h-3 w-3" aria-hidden="true" />
                  <span>Clear all</span>
                </button>
              </div>
              <ul className="max-h-60 space-y-2 overflow-y-auto pr-0.5">
                {notifications.map((n) => (
                  <li
                    key={n.id}
                    className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] p-2.5"
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <p className="text-[11px] font-semibold text-[rgb(var(--color-brand))]">
                          {n.appName}
                        </p>
                        <p className="truncate text-xs font-medium text-[rgb(var(--color-text))]">
                          {n.title}
                        </p>
                        <p className="mt-0.5 text-[11px] text-[rgb(var(--color-text-secondary))]">
                          {n.body}
                        </p>
                      </div>
                      <button
                        type="button"
                        onClick={() => dismissNotification(n.id)}
                        aria-label={`Dismiss notification ${n.title}`}
                        className="rounded p-0.5 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))]"
                      >
                        <X className="h-3 w-3" aria-hidden="true" />
                      </button>
                    </div>
                    {n.supportsQuickReply && (
                      <div className="mt-2 flex gap-1.5">
                        <input
                          type="text"
                          value={replyDrafts[n.id] ?? ""}
                          onChange={(e) =>
                            setReplyDrafts((prev) => ({
                              ...prev,
                              [n.id]: e.target.value,
                            }))
                          }
                          placeholder="Quick reply…"
                          className="input flex-1 px-2 py-1 text-[11px]"
                        />
                        <button
                          type="button"
                          onClick={() => void handleQuickReply(n.id)}
                          aria-label="Send reply"
                          className="btn-primary px-2 py-1"
                        >
                          <Send className="h-3 w-3" aria-hidden="true" />
                        </button>
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            </>
          )}
        </Tabs.Content>

        <Tabs.Content value="clipboard" className="space-y-2.5 focus:outline-none">
          {!settings.capabilities.clipboardSync && (
            <p className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-[11px] text-[rgb(var(--color-text-secondary))]">
              Clipboard sync is not available in this build.
            </p>
          )}
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={!settings.capabilities.clipboardSync}
              aria-label={
                !settings.capabilities.clipboardSync
                  ? "Clipboard sync unavailable"
                  : settings.clipboardPaused
                    ? "Resume clipboard sync"
                    : "Pause clipboard sync"
              }
              onClick={() => settings.setClipboardPaused(!settings.clipboardPaused)}
              className="btn-secondary flex-1 gap-1.5 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-50"
            >
              {settings.clipboardPaused ? (
                <>
                  <Play className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>Resume clipboard sync</span>
                </>
              ) : (
                <>
                  <Pause className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>Pause clipboard sync</span>
                </>
              )}
            </button>
            <button
              type="button"
              disabled={!settings.capabilities.clipboardSync}
              aria-label={
                !settings.capabilities.clipboardSync
                  ? "Sync clipboard unavailable"
                  : "Sync clipboard"
              }
              onClick={() => void handleSyncLocalClipboard()}
              className="btn-primary flex-1 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-50"
            >
              Sync clipboard
            </button>
          </div>

          {clipboardEntries.length === 0 ? (
            <div className="rounded-xl border border-dashed border-[rgb(var(--color-border))] px-3 py-5 text-center">
              <p className="text-xs font-medium text-[rgb(var(--color-text))]">
                Clipboard history is empty
              </p>
              <p className="mt-1 text-[11px] text-[rgb(var(--color-text-secondary))]">
                Entries are held in memory only and deduplicated by SHA-256 to prevent echo loops.
              </p>
            </div>
          ) : (
            <>
              <div className="flex justify-end">
                <button
                  type="button"
                  onClick={clearClipboard}
                  className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
                >
                  <Trash2 className="h-3 w-3" aria-hidden="true" />
                  <span>Clear</span>
                </button>
              </div>
              <ul className="max-h-56 space-y-2 overflow-y-auto pr-0.5">
                {clipboardEntries.map((item) => (
                  <li
                    key={item.id}
                    className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] p-2.5"
                  >
                    <p className="line-clamp-2 break-words text-xs text-[rgb(var(--color-text))]">
                      {item.text}
                    </p>
                    <div className="mt-1.5 flex items-center justify-between gap-2 text-[10px] text-[rgb(var(--color-text-secondary))]">
                      <span className="font-mono tabular-nums">
                        {item.source} · {item.sha256.slice(0, 8)}
                      </span>
                      <button
                        type="button"
                        onClick={() => void handleCopyBack(item.text)}
                        className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]"
                      >
                        <Copy className="h-3 w-3" aria-hidden="true" />
                        <span>Copy</span>
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            </>
          )}
        </Tabs.Content>

        <Tabs.Content value="lan" className="space-y-3 focus:outline-none">
          {!settings.capabilities.lan && (
            <p className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-[11px] text-[rgb(var(--color-text-secondary))]">
              LAN continuity and Opus audio are not available in this build.
            </p>
          )}
          <div className="rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2 text-xs">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[rgb(var(--color-text-secondary))]">Handoff</span>
              <span className="font-medium text-[rgb(var(--color-text))]">
                {settings.capabilities.lan
                  ? (HANDOFF_LABEL[handoffState] ?? handoffState)
                  : "Unavailable in this build"}
              </span>
            </div>
            <p className="mt-1 text-[11px] text-[rgb(var(--color-text-secondary))]">
              mDNS: <span className="font-mono">_openmirror._tcp.local</span>
              {lastRttMs != null ? ` · RTT ${lastRttMs} ms` : ""}
            </p>
          </div>

          <div className="space-y-2 rounded-xl border border-[rgb(var(--color-border))] px-3 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor="audio-vol-slider"
                className="inline-flex items-center gap-1.5 text-xs font-medium text-[rgb(var(--color-text))]"
              >
                {settings.audioMuted || !settings.audioForwarding ? (
                  <VolumeX className="h-3.5 w-3.5 text-[rgb(var(--color-text-secondary))]" aria-hidden="true" />
                ) : (
                  <Volume2 className="h-3.5 w-3.5 text-[rgb(var(--color-brand))]" aria-hidden="true" />
                )}
                <span>Opus Audio{!settings.capabilities.audio ? " (unavailable)" : ""}</span>
              </label>
              <button
                type="button"
                disabled={!audioAvailable}
                onClick={() => settings.setAudioMuted(!settings.audioMuted)}
                className="rounded-md px-2 py-0.5 text-[11px] text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {!audioAvailable
                  ? "Off"
                  : settings.audioMuted
                    ? "Unmute"
                    : `${settings.audioVolume}%`}
              </button>
            </div>
            <input
              id="audio-vol-slider"
              type="range"
              min={0}
              max={100}
              disabled={!audioAvailable}
              value={settings.audioMuted ? 0 : settings.audioVolume}
              onChange={(e) => {
                if (settings.audioMuted) settings.setAudioMuted(false);
                settings.setAudioVolume(Number(e.target.value));
              }}
              className="w-full accent-[rgb(var(--color-brand))] disabled:cursor-not-allowed disabled:opacity-50"
            />

            <div className="flex items-center justify-between gap-2 pt-1">
              <label
                htmlFor="audio-output-device"
                className="text-xs font-medium text-[rgb(var(--color-text))]"
              >
                Output device
              </label>
              <select
                id="audio-output-device"
                disabled={!audioAvailable}
                value={settings.audioOutputDevice}
                onChange={(e) => settings.setAudioOutputDevice(e.target.value)}
                className="input max-w-[190px] px-2 py-1 text-[11px] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <option value="">System default</option>
                {settings.audioOutputDevice &&
                  !audioDevices.some((d) => d.name === settings.audioOutputDevice) && (
                    <option value={settings.audioOutputDevice}>
                      {settings.audioOutputDevice} (unavailable)
                    </option>
                  )}
                {audioDevices
                  .filter((d) => d.name !== "")
                  .map((d) => (
                    <option key={d.name} value={d.name}>
                      {d.name}
                      {d.is_default ? " (default)" : ""}
                    </option>
                  ))}
              </select>
            </div>

            <div className="flex items-center justify-between gap-2 pt-1">
              <label
                htmlFor="bitrate-slider"
                className="text-xs font-medium text-[rgb(var(--color-text))]"
              >
                LAN bitrate ceiling{!settings.capabilities.lan ? " (unavailable)" : ""}
              </label>
              <span className="text-[11px] text-[rgb(var(--color-text-secondary))] tabular-nums">
                {Math.round(settings.maxBitrateKbps / 1000)} Mbps
              </span>
            </div>
            <input
              id="bitrate-slider"
              type="range"
              min={1}
              max={25}
              disabled={!settings.capabilities.lan}
              value={Math.round(settings.maxBitrateKbps / 1000)}
              onChange={(e) =>
                settings.setMaxBitrateKbps(Number(e.target.value) * 1000)
              }
              className="w-full accent-[rgb(var(--color-brand))] disabled:cursor-not-allowed disabled:opacity-50"
            />
          </div>

          <div className="space-y-2 rounded-xl border border-[rgb(var(--color-border))] px-3 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <p className="text-[11px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
                Discovered LAN devices
              </p>
              <button
                type="button"
                disabled={!settings.capabilities.lan || discovering}
                aria-label="Discover LAN devices"
                onClick={() => void handleDiscoverEndpoints()}
                className="btn-secondary px-2.5 py-1 text-[11px] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {discovering ? "Discovering…" : "Discover"}
              </button>
            </div>
            {discoverError && (
              <p className="text-[11px] text-[rgb(var(--color-error))]">{discoverError}</p>
            )}
            {discoveredEndpoints.length === 0 ? (
              <p className="text-[11px] text-[rgb(var(--color-text-secondary))]">
                No devices discovered yet. Devices on the same Wi-Fi network advertise{" "}
                <span className="font-mono">_openmirror._tcp.local</span>.
              </p>
            ) : (
              <ul className="max-h-32 space-y-1.5 overflow-y-auto pr-0.5">
                {discoveredEndpoints.map((ep) => {
                  const saved = savedEndpoints.some(
                    (item) => item.fingerprint === ep.fingerprint,
                  );
                  return (
                    <li
                      key={ep.fingerprint}
                      className="flex items-center justify-between gap-2 rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2.5 py-1.5"
                    >
                      <div className="min-w-0">
                        <p className="truncate text-xs font-medium text-[rgb(var(--color-text))]">
                          {ep.label}
                        </p>
                        <p className="truncate font-mono text-[10px] text-[rgb(var(--color-text-secondary))]">
                          {ep.host}:{ep.port} · {ep.fingerprint.slice(0, 8)}
                        </p>
                      </div>
                      <button
                        type="button"
                        disabled={
                          !settings.capabilities.lan || saved || savingFingerprint === ep.fingerprint
                        }
                        aria-label={`Save ${ep.label}`}
                        onClick={() => void handleSaveEndpoint(ep)}
                        className="btn-secondary px-2 py-1 text-[11px] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {saved
                          ? "Saved"
                          : savingFingerprint === ep.fingerprint
                            ? "Saving…"
                            : "Save"}
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>

          <form onSubmit={handlePairEndpoint} className="space-y-2 rounded-xl border border-[rgb(var(--color-border))] px-3 py-2.5">
            <p className="text-[11px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
              Pair LAN device
            </p>
            <div className="flex gap-1.5">
              <input
                type="text"
                aria-label="LAN device address"
                disabled={!settings.capabilities.lan || pairing}
                value={addressInput}
                onChange={(e) => {
                  setAddressInput(e.target.value);
                  if (endpointError) setEndpointError(null);
                }}
                placeholder="192.168.1.20:7200"
                className="input min-w-0 flex-1 px-2.5 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-50"
              />
              <button
                type="submit"
                disabled={!settings.capabilities.lan || pairing}
                aria-label={
                  !settings.capabilities.lan
                    ? "Pair LAN device unavailable in this build"
                    : "Pair LAN device"
                }
                className="btn-primary px-2.5 py-1.5 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
            <input
              type="text"
              aria-label="LAN device nickname"
              disabled={!settings.capabilities.lan || pairing}
              value={labelInput}
              onChange={(e) => setLabelInput(e.target.value)}
              placeholder="Optional nickname (e.g. Pixel 9 LAN)"
              className="input w-full px-2.5 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-50"
            />
            {endpointError && (
              <p role="alert" className="text-[11px] text-[rgb(var(--color-error))]">
                {endpointError}
              </p>
            )}
            {pairing && (
              <p className="text-[11px] text-[rgb(var(--color-text-secondary))]">
                Connecting to LAN device…
              </p>
            )}
          </form>

          {pendingPair && (
            <div
              role="group"
              aria-label="Verify LAN pairing"
              className="space-y-2 rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-3 py-2.5"
            >
              <p className="text-xs font-medium text-[rgb(var(--color-text))]">
                Compare this code on {pendingPair.label}
              </p>
              <p className="break-words font-mono text-sm font-semibold text-[rgb(var(--color-brand))]">
                {pendingPair.sas}
              </p>
              <p className="truncate font-mono text-[10px] text-[rgb(var(--color-text-secondary))]">
                Fingerprint {pendingPair.fingerprint}
              </p>
              <div className="flex gap-1.5">
                <button
                  type="button"
                  disabled={pairActionPending}
                  onClick={() => void handleVerifyPair()}
                  className="btn-primary flex-1 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Verify fingerprint
                </button>
                <button
                  type="button"
                  disabled={pairActionPending}
                  onClick={() => void handleRejectPair()}
                  className="btn-secondary flex-1 py-1.5 text-xs disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Reject
                </button>
              </div>
            </div>
          )}

          <div className="space-y-1.5 rounded-xl border border-[rgb(var(--color-border))] px-3 py-2.5">
            <p className="text-[11px] font-semibold uppercase tracking-wider text-[rgb(var(--color-text-secondary))]">
              Saved LAN endpoints
            </p>
            {savedLoading && (
              <p className="text-[11px] text-[rgb(var(--color-text-secondary))]">
                Loading saved endpoints…
              </p>
            )}
            {savedError && (
              <p role="alert" className="text-[11px] text-[rgb(var(--color-error))]">
                {savedError}
              </p>
            )}
            {!savedLoading && !savedError && savedEndpoints.length === 0 && (
              <p className="text-[11px] text-[rgb(var(--color-text-secondary))]">
                Saved LAN devices appear here.
              </p>
            )}
            {savedEndpoints.length > 0 && (
              <ul className="max-h-32 space-y-1.5 overflow-y-auto pr-0.5">
                {savedEndpoints.map((ep) => (
                  <li
                    key={ep.fingerprint}
                    className="flex items-center justify-between gap-2 rounded-xl border border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg))] px-2.5 py-1.5"
                  >
                    <div className="min-w-0">
                      <p className="truncate text-xs font-medium text-[rgb(var(--color-text))]">
                        {ep.label}
                      </p>
                      <p className="truncate font-mono text-[10px] text-[rgb(var(--color-text-secondary))]">
                        {ep.host}:{ep.port} · {ep.fingerprint.slice(0, 8)}
                      </p>
                    </div>
                    <button
                      type="button"
                      disabled={deletingFingerprint === ep.fingerprint}
                      onClick={() => void handleDeleteEndpoint(ep)}
                      aria-label={`Delete ${ep.label}`}
                      className="rounded p-1 text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-error))] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <Trash2 className="h-3 w-3" aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </Tabs.Content>
      </Tabs.Root>
    </div>
  );
}
