import { useState, useEffect } from "react";
import { useNavigate } from "react-router-dom";
import { Smartphone, Tablet, ArrowRight, ArrowLeft, Check, Shield, Monitor, Zap } from "lucide-react";

const ONBOARDING_KEY = "openmirror_onboarding_complete";

const steps = [
  {
    title: "Welcome to OpenMirror",
    description: "End-to-end encrypted screen mirroring for Android and iOS devices.",
    icon: Shield,
    color: "text-green-500",
  },
  {
    title: "Connect Your Device",
    description: "Plug in your Android phone via USB or connect over WiFi. iOS devices use the companion app.",
    icon: Smartphone,
    color: "text-blue-500",
  },
  {
    title: "Mirror Your Screen",
    description: "Your device screen appears in real-time with sub-20ms latency.",
    icon: Monitor,
    color: "text-purple-500",
  },
  {
    title: "Full Control",
    description: "Tap, swipe, and type directly from your desktop. All input is encrypted end-to-end.",
    icon: Zap,
    color: "text-yellow-500",
  },
  {
    title: "You're Ready!",
    description: "Start mirroring by connecting your device. All traffic stays on your local network.",
    icon: Check,
    color: "text-green-500",
  },
];

export function hasCompletedOnboarding(): boolean {
  return localStorage.getItem(ONBOARDING_KEY) === "true";
}

export default function Onboarding() {
  const [currentStep, setCurrentStep] = useState(0);
  const navigate = useNavigate();

  useEffect(() => {
    if (hasCompletedOnboarding()) {
      navigate("/dashboard", { replace: true });
    }
  }, [navigate]);

  const completeOnboarding = () => {
    localStorage.setItem(ONBOARDING_KEY, "true");
    navigate("/dashboard");
  };

  const handleNext = () => {
    if (currentStep < steps.length - 1) {
      setCurrentStep(currentStep + 1);
    } else {
      completeOnboarding();
    }
  };

  const handleBack = () => {
    if (currentStep > 0) {
      setCurrentStep(currentStep - 1);
    }
  };

  const handleSkip = () => {
    completeOnboarding();
  };

  const step = steps[currentStep];
  const Icon = step.icon;

  return (
    <div className="flex h-full items-center justify-center p-8">
      <div className="max-w-md text-center">
        {/* Progress indicator */}
        <div className="flex justify-center gap-2 mb-8">
          {steps.map((_, index) => (
            <div
              key={index}
              className={`h-1.5 w-8 rounded-full transition-colors ${
                index <= currentStep
                  ? "bg-[rgb(var(--color-brand))]"
                  : "bg-[rgb(var(--color-bg-tertiary))]"
              }`}
            />
          ))}
        </div>

        {/* Icon */}
        <div className="flex justify-center mb-6">
          <div className="flex h-16 w-16 items-center justify-center rounded-full bg-[rgb(var(--color-bg-tertiary))]">
            <Icon className={`h-8 w-8 ${step.color}`} />
          </div>
        </div>

        {/* Content */}
        <h1 className="mb-2 text-2xl font-bold">{step.title}</h1>
        <p className="mb-8 text-sm text-[rgb(var(--color-text-secondary))]">
          {step.description}
        </p>

        {/* Navigation */}
        <div className="flex items-center justify-between">
          {currentStep > 0 ? (
            <button
              onClick={handleBack}
              className="btn-ghost text-sm inline-flex items-center gap-1"
            >
              <ArrowLeft className="h-3 w-3" /> Back
            </button>
          ) : (
            <button
              onClick={handleSkip}
              className="btn-ghost text-sm inline-flex items-center gap-1"
            >
              Skip for now
            </button>
          )}

          <button onClick={handleNext} className="btn-primary text-sm inline-flex items-center gap-1">
            {currentStep === steps.length - 1 ? "Get Started" : "Next"}
            <ArrowRight className="h-3 w-3" />
          </button>
        </div>
      </div>
    </div>
  );
}
