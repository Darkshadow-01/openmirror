import { useSearchParams } from "react-router-dom";
import * as Tabs from "@radix-ui/react-tabs";
import * as Switch from "@radix-ui/react-switch";
import { useSettingsStore } from "@/stores/settingsStore";
import clsx from "clsx";

const sections = [
  { id: "general", label: "General" },
  { id: "devices", label: "Devices" },
  { id: "security", label: "Security" },
  { id: "network", label: "Network" },
  { id: "about", label: "About" },
] as const;

export default function Settings() {
  const [searchParams, setSearchParams] = useSearchParams();
  const section = searchParams.get("section") || "general";
  const settings = useSettingsStore();

  return (
    <div className="flex h-full">
      <Tabs.Root
        value={section}
        onValueChange={(v) => setSearchParams({ section: v })}
        orientation="vertical"
        className="flex w-full"
      >
        <Tabs.List className="flex w-44 flex-col border-r border-[rgb(var(--color-border))] p-2 gap-1">
          {sections.map((s) => (
            <Tabs.Trigger
              key={s.id}
              value={s.id}
              className={clsx(
                "rounded-md px-3 py-2 text-left text-sm transition-colors",
                section === s.id
                  ? "bg-[rgb(var(--color-brand))/10] text-[rgb(var(--color-brand))] font-medium"
                  : "text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]",
              )}
            >
              {s.label}
            </Tabs.Trigger>
          ))}
        </Tabs.List>

        <div className="flex-1 overflow-y-auto p-6">
          <Tabs.Content value="general" className="space-y-4">
            <h2 className="text-sm font-semibold">General</h2>
            <SettingRow label="Auto-connect USB devices">
              <Switch.Root
                checked={settings.autoConnectUsb}
                onCheckedChange={settings.setAutoConnectUsb}
                className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
              >
                <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
              </Switch.Root>
            </SettingRow>
            <SettingRow label="Dark mode">
              <Switch.Root
                checked={settings.theme === "dark"}
                onCheckedChange={(checked) => settings.setTheme(checked ? "dark" : "light")}
                className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
              >
                <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
              </Switch.Root>
            </SettingRow>
          </Tabs.Content>

          <Tabs.Content value="devices" className="space-y-4">
            <h2 className="text-sm font-semibold">Devices</h2>
            <p className="text-xs text-[rgb(var(--color-text-secondary))]">
              Paired devices will appear here once connected.
            </p>
          </Tabs.Content>

          <Tabs.Content value="security" className="space-y-4">
            <h2 className="text-sm font-semibold">Security</h2>
            <SettingRow label="Require SAS verification">
              <Switch.Root
                checked={settings.requireSasVerification}
                onCheckedChange={settings.setRequireSas}
                className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
              >
                <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
              </Switch.Root>
            </SettingRow>
          </Tabs.Content>

          <Tabs.Content value="network" className="space-y-4">
            <h2 className="text-sm font-semibold">Network</h2>
            <SettingRow label="WiFi discovery">
              <Switch.Root
                checked={settings.wifiDiscoveryEnabled}
                onCheckedChange={settings.setWifiDiscovery}
                className="h-5 w-9 rounded-full bg-[rgb(var(--color-border))] data-[state=checked]:bg-[rgb(var(--color-brand))]"
              >
                <Switch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-white transition-transform data-[state=checked]:translate-x-[18px]" />
              </Switch.Root>
            </SettingRow>
          </Tabs.Content>

          <Tabs.Content value="about" className="space-y-4">
            <h2 className="text-sm font-semibold">About</h2>
            <div className="space-y-1 text-sm">
              <p>
                <span className="text-[rgb(var(--color-text-secondary))]">
                  Version:
                </span>{" "}
                0.1.0
              </p>
              <p>
                <span className="text-[rgb(var(--color-text-secondary))]">
                  License:
                </span>{" "}
                Apache 2.0
              </p>
            </div>
          </Tabs.Content>
        </div>
      </Tabs.Root>
    </div>
  );
}

function SettingRow({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between rounded-lg border border-[rgb(var(--color-border))] px-4 py-3">
      <span className="text-sm">{label}</span>
      {children}
    </div>
  );
}
