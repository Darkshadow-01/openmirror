import { NavLink } from "react-router-dom";
import {
  LayoutDashboard,
  Smartphone,
  History,
  Settings,
  Monitor,
} from "lucide-react";
import clsx from "clsx";

const navItems = [
  { to: "/dashboard", icon: LayoutDashboard, label: "Dashboard" },
  { to: "/devices", icon: Smartphone, label: "Devices" },
  { to: "/sessions", icon: History, label: "Sessions" },
  { to: "/settings", icon: Settings, label: "Settings" },
];

export function Sidebar() {
  return (
    <aside className="flex h-full w-56 flex-col border-r border-[rgb(var(--color-border))] bg-[rgb(var(--color-bg-secondary))]">
      <div className="flex items-center gap-2 border-b border-[rgb(var(--color-border))] px-4 py-3">
        <Monitor className="h-5 w-5 text-[rgb(var(--color-brand))]" />
        <span className="text-sm font-semibold">OpenMirror</span>
      </div>

      <nav className="flex-1 space-y-1 p-2">
        {navItems.map((item) => (
          <NavLink
            key={item.to}
            to={item.to}
            className={({ isActive }) =>
              clsx(
                "flex items-center gap-3 rounded-md px-3 py-2 text-sm transition-colors",
                isActive
                  ? "bg-[rgb(var(--color-brand))/10] text-[rgb(var(--color-brand))] font-medium"
                  : "text-[rgb(var(--color-text-secondary))] hover:bg-[rgb(var(--color-bg-tertiary))] hover:text-[rgb(var(--color-text))]",
              )
            }
          >
            <item.icon className="h-4 w-4" />
            {item.label}
          </NavLink>
        ))}
      </nav>

      <div className="border-t border-[rgb(var(--color-border))] px-4 py-3">
        <p className="text-xs text-[rgb(var(--color-text-secondary))]">
          OpenMirror v0.1.0
        </p>
      </div>
    </aside>
  );
}
