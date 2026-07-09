import SwiftUI

struct OnboardingView: View {
    @State private var currentStep = 0
    @AppStorage("hasCompletedOnboarding") private var hasCompletedOnboarding = false
    
    let steps = [
        OnboardingStep(
            title: "Welcome to OpenMirror",
            description: "Mirror your iPhone screen to your desktop with end-to-end encryption.",
            icon: "lock.shield"
        ),
        OnboardingStep(
            title: "Start Screen Recording",
            description: "Open Control Center and tap the Screen Recording button. Select OpenMirror as the broadcast app.",
            icon: "record.circle"
        ),
        OnboardingStep(
            title: "Connect to Desktop",
            description: "Make sure your desktop app is running. Your iPhone will appear in the device list.",
            icon: "desktopcomputer"
        ),
        OnboardingStep(
            title: "End-to-End Encrypted",
            description: "All traffic is encrypted with X25519 key exchange and ChaCha20-Poly1305. No data leaves your local network.",
            icon: "lock.shield.fill"
        ),
        OnboardingStep(
            title: "You're Ready!",
            description: "Start mirroring by tapping the Screen Recording button in Control Center.",
            icon: "checkmark.circle.fill"
        )
    ]
    
    var body: some View {
        VStack(spacing: 24) {
            TabView(selection: $currentStep) {
                ForEach(0..<steps.count, id: \.self) { index in
                    VStack(spacing: 16) {
                        Image(systemName: steps[index].icon)
                            .font(.system(size: 64))
                            .foregroundColor(.accentColor)
                        
                        Text(steps[index].title)
                            .font(.title)
                            .bold()
                        
                        Text(steps[index].description)
                            .font(.body)
                            .multilineTextAlignment(.center)
                            .foregroundColor(.secondary)
                    }
                    .padding()
                    .tag(index)
                }
            }
            .tabViewStyle(.page)
            
            HStack {
                if currentStep > 0 {
                    Button("Back") {
                        withAnimation {
                            currentStep -= 1
                        }
                    }
                }
                
                Spacer()
                
                if currentStep < steps.count - 1 {
                    Button("Next") {
                        withAnimation {
                            currentStep += 1
                        }
                    }
                } else {
                    Button("Get Started") {
                        hasCompletedOnboarding = true
                    }
                    .bold()
                }
            }
            .padding()
        }
    }
}

struct OnboardingStep {
    let title: String
    let description: String
    let icon: String
}

#Preview {
    OnboardingView()
}
