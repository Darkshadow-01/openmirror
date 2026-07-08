import { useNavigate } from "react-router-dom";
import { Smartphone, Tablet, ArrowRight } from "lucide-react";

export default function Onboarding() {
  const navigate = useNavigate();

  return (
    <div className="flex h-full items-center justify-center p-8">
      <div className="max-w-md text-center">
        <h1 className="mb-2 text-2xl font-bold">OpenMirror</h1>
        <p className="mb-8 text-sm text-[rgb(var(--color-text-secondary))]">
          End-to-end encrypted screen mirroring
        </p>

        <div className="grid grid-cols-2 gap-4 mb-8">
          <button
            onClick={() => navigate("/dashboard")}
            className="card flex flex-col items-center gap-3 py-8 hover:border-[rgb(var(--color-brand))] transition-colors"
          >
            <Smartphone className="h-8 w-8 text-[rgb(var(--color-brand))]" />
            <span className="text-sm font-medium">Set up Android</span>
            <span className="text-xs text-[rgb(var(--color-text-secondary))]">
              USB or WiFi
            </span>
          </button>

          <button
            onClick={() => navigate("/dashboard")}
            className="card flex flex-col items-center gap-3 py-8 hover:border-[rgb(var(--color-brand))] transition-colors"
          >
            <Tablet className="h-8 w-8 text-[rgb(var(--color-brand))]" />
            <span className="text-sm font-medium">Set up iPhone</span>
            <span className="text-xs text-[rgb(var(--color-text-secondary))]">
              Companion app
            </span>
          </button>
        </div>

        <button
          onClick={() => navigate("/dashboard")}
          className="btn-ghost text-sm inline-flex items-center gap-1"
        >
          Skip for now <ArrowRight className="h-3 w-3" />
        </button>
      </div>
    </div>
  );
}
