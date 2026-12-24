import { useCallback, useEffect, useState } from "react";
import { invoke } from "@/lib/ipc";
import type { CheckStatus, DiagnosticsReport } from "@/bindings";

const statusTone: Record<CheckStatus, string> = {
  ok: "text-[rgb(var(--color-success))]",
  warn: "text-amber-500",
  error: "text-[rgb(var(--color-error))]",
  unavailable: "text-[rgb(var(--color-text-secondary))]",
};

/** Redacted connection diagnostics shared with `openmirror diagnose` (#94). */
export function DiagnosticsPanel() {
  const [report, setReport] = useState<DiagnosticsReport | null>(null);
  const [running, setRunning] = useState(false);
  const [failed, setFailed] = useState(false);

  const run = useCallback(() => {
    setRunning(true);
    setFailed(false);
    invoke("diagnose_connection", {
      transport: null,
      host: null,
      port: null,
      fingerprint: null,
    })
      .then((next) => setReport(next))
      .catch((error) => {
        console.error("diagnose_connection:", error);
        setFailed(true);
      })
      .finally(() => setRunning(false));
  }, []);

  useEffect(() => {
    run();
  }, [run]);

  const session = report?.session;

  return (
    <div className="space-y-4" data-testid="diagnostics-panel">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="text-sm font-semibold">Connection diagnostics</h2>
          <p className="text-xs text-[rgb(var(--color-text-secondary))]">
            Redacted checks for ADB, keychain, mDNS, LAN reachability, port, firewall and trust pin.
          </p>
        </div>
        <button
          type="button"
          onClick={run}
          disabled={running}
          className="btn-secondary shrink-0 px-3 py-1.5 text-xs disabled:opacity-50"
        >
          {running ? "Running…" : "Run diagnostics"}
        </button>
      </div>

      {failed && (
        <p
          role="alert"
          className="rounded-lg border border-[rgb(var(--color-error))]/30 bg-[rgb(var(--color-error))]/5 px-3 py-2 text-xs text-[rgb(var(--color-error))]"
        >
          Diagnostics could not run. Try again from the desktop app.
        </p>
      )}

      {session && (
        <section aria-label="Session" className="space-y-2">
          <h3 className="text-xs font-semibold uppercase tracking-wide text-[rgb(var(--color-text-secondary))]">
            Session
          </h3>
          {!session.connected && (
            <p className="text-xs text-[rgb(var(--color-text-secondary))]">
              No active session. Start a connection for live transport details.
            </p>
          )}
          <dl className="grid grid-cols-2 gap-x-4 gap-y-1.5 rounded-lg border border-[rgb(var(--color-border))] px-3 py-2.5 text-xs">
            <Field label="Transport" value={session.transport} testId="diagnostics-transport" />
            <Field label="Route" value={session.route} testId="diagnostics-route" />
            <Field label="Port" value={session.port == null ? null : String(session.port)} testId="diagnostics-port" />
            <Field label="Key epoch" value={session.key_epoch == null ? null : String(session.key_epoch)} testId="diagnostics-key-epoch" />
            <Field
              label="Latency"
              value={session.rtt_ms == null ? null : `${session.rtt_ms} ms`}
              testId="diagnostics-latency"
            />
            <Field
              label="ABR bitrate"
              value={
                session.abr_bitrate_kbps == null
                  ? null
                  : `${session.abr_bitrate_kbps} kbps`
              }
              testId="diagnostics-abr"
            />
            <Field
              label="SAS verified"
              value={
                session.sas_verified == null
                  ? null
                  : session.sas_verified
                    ? "Verified"
                    : "Pending"
              }
              testId="diagnostics-sas"
            />
            <Field label="Last error" value={session.last_error} testId="diagnostics-last-error" />
          </dl>
        </section>
      )}

      {report && (
        <section aria-label="Checks" className="space-y-2">
          <h3 className="text-xs font-semibold uppercase tracking-wide text-[rgb(var(--color-text-secondary))]">
            Checks
          </h3>
          <ul className="space-y-2">
            {report.checks.map((check) => (
              <li
                key={check.id}
                data-testid={`diagnostic-check-${check.id}`}
                className="rounded-lg border border-[rgb(var(--color-border))] px-3 py-2.5"
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <p className="text-xs font-medium">{check.summary}</p>
                    {check.hint && (
                      <p className="mt-1 text-xs text-[rgb(var(--color-text-secondary))]">
                        {check.hint}
                      </p>
                    )}
                  </div>
                  <span
                    className={`shrink-0 text-[11px] font-semibold uppercase ${statusTone[check.status]}`}
                  >
                    {check.status}
                  </span>
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

function Field({
  label,
  value,
  testId,
}: {
  label: string;
  value: string | null;
  testId: string;
}) {
  return (
    <div>
      <dt className="text-[rgb(var(--color-text-secondary))]">{label}</dt>
      <dd data-testid={testId} className="font-medium">
        {value ?? "Unavailable"}
      </dd>
    </div>
  );
}
