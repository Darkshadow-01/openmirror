import { useEffect, useState } from "react";
import {
  RotateCw,
  Scan,
  Video,
  VideoOff,
  Shield,
  LogOut,
  Timer,
  Volume2,
  VolumeX,
  Camera,
} from "lucide-react";
import type { Session } from "@/types/session";

interface ToolbarProps {
  session: Session;
  visible?: boolean;
  onRotate?: () => void;
  onScale?: () => void;
  onScreenshot?: () => void;
  onSecurity?: () => void;
  onDisconnect: () => void;
  onMuteToggle?: () => void;
  isMuted?: boolean;
  volume?: number;
  onVolumeChange?: (volume: number) => void;
  isRecording?: boolean;
  onRecordToggle?: () => void;
}

function formatElapsed(start: number): string {
  const sec = Math.floor((Date.now() - start) / 1000);
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}

export function Toolbar({
  session,
  visible = true,
  onRotate,
  onScale,
  onScreenshot,
  onSecurity,
  onDisconnect,
  onMuteToggle,
  isMuted = false,
  volume = 1.0,
  onVolumeChange,
  isRecording = false,
  onRecordToggle,
}: ToolbarProps) {
  const [elapsed, setElapsed] = useState("0:00");

  useEffect(() => {
    if (!session?.startedAt) return;
    setElapsed(formatElapsed(session.startedAt));
    const id = setInterval(() => setElapsed(formatElapsed(session.startedAt)), 1000);
    return () => clearInterval(id);
  }, [session?.startedAt]);

  return (
    <div
      className={`absolute top-0 left-0 right-0 z-10 flex h-12 items-center justify-between bg-gradient-to-b from-black/60 to-transparent px-4 transition-opacity duration-300 ${
        visible ? "opacity-100" : "opacity-0 pointer-events-none"
      }`}
    >
      <div className="flex items-center gap-3">
        <span className="text-sm font-medium text-white">
          {session.deviceName}
        </span>
        {session.platform === "ios" && (
          <span className="badge bg-yellow-500/20 text-yellow-300 text-[10px]">
            Read-only
          </span>
        )}
        <span className="badge bg-white/10 text-white text-[10px]">
          {session.transport.toUpperCase()}
        </span>
      </div>

      <div className="flex items-center gap-2">
        <span className="text-xs text-white/60">{elapsed}</span>
        <button className="btn-ghost p-1.5 text-white/80 hover:text-white hover:bg-white/10">
          <Timer className="h-4 w-4" />
          <span className="ml-1 text-xs">
            {session.latencyMs ? `${session.latencyMs}ms` : "--"}
          </span>
        </button>
      </div>

      <div className="flex items-center gap-1">
        {onMuteToggle && (
          <button
            onClick={onMuteToggle}
            className="btn-ghost p-1.5 text-white/80 hover:text-white hover:bg-white/10"
            title={isMuted ? "Unmute" : "Mute"}
          >
            {isMuted ? <VolumeX className="h-4 w-4" /> : <Volume2 className="h-4 w-4" />}
          </button>
        )}
        {onVolumeChange && (
          <input
            type="range"
            min="0"
            max="2"
            step="0.1"
            value={volume}
            onChange={(e) => onVolumeChange(parseFloat(e.target.value))}
            className="w-16 h-1 accent-white/80"
            title="Volume"
          />
        )}
        {onRotate && (
          <button
            onClick={onRotate}
            className="btn-ghost p-1.5 text-white/80 hover:text-white hover:bg-white/10"
            title="Rotate"
          >
            <RotateCw className="h-4 w-4" />
          </button>
        )}
        {onScale && (
          <button
            onClick={onScale}
            className="btn-ghost p-1.5 text-white/80 hover:text-white hover:bg-white/10"
            title="Scale"
          >
            <Scan className="h-4 w-4" />
          </button>
        )}
        {onScreenshot && (
          <button
            onClick={onScreenshot}
            className="btn-ghost p-1.5 text-white/80 hover:text-white hover:bg-white/10"
            title="Screenshot"
          >
            <Camera className="h-4 w-4" />
          </button>
        )}
        <button
          onClick={onRecordToggle}
          className={`btn-ghost p-1.5 ${isRecording ? 'text-red-400 hover:text-red-300' : 'text-white/80 hover:text-white hover:bg-white/10'}`}
          title={isRecording ? "Stop Recording" : "Record"}
        >
          {isRecording ? <VideoOff className="h-4 w-4" /> : <Video className="h-4 w-4" />}
          {isRecording && (
            <span className="ml-1 text-xs text-red-400">REC</span>
          )}
        </button>
        {onSecurity && (
          <button
            onClick={onSecurity}
            className="btn-ghost p-1.5 text-white/80 hover:text-white hover:bg-white/10"
            title="Security"
          >
            <Shield className="h-4 w-4" />
          </button>
        )}
        {onDisconnect && (
          <button
            onClick={onDisconnect}
            className="btn-ghost p-1.5 text-red-400 hover:text-red-300 hover:bg-white/10"
            title="Disconnect (Ctrl+W)"
          >
            <LogOut className="h-4 w-4" />
          </button>
        )}
      </div>
    </div>
  );
}
