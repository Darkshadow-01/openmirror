# Product Guidelines: OpenMirror

---

## 1. Tone & Voice

**Apple-like simplicity.** Clean, minimal, no fluff.

- **Concise:** Short sentences. No filler words.
- **Precise:** Technical accuracy over flowery language.
- **Calm:** Never urgent, never loud. Let the product speak.
- **Confident:** State facts. Avoid "we believe" or "we think".

### Writing Rules
- One idea per sentence.
- Active voice: "Tap Connect" not "The Connect button should be tapped".
- No jargon without explanation on first use.
- Use "you" for the user, not "the user".
- Avoid exclamation marks. One per page maximum.

---

## 2. UX Principles

### Zero-Config First
- Plug in USB → mirror appears. No setup wizard.
- WiFi → mDNS auto-discovery. No manual IP entry.
- Sensible defaults for everything. Settings exist for power users only.

### Simple by Default
- Show the 20% of features that cover 80% of use cases.
- Hide advanced options behind progressive disclosure.
- One primary action per screen. Clear CTAs.

### Always Transparent
- Latency counter visible at all times.
- Encryption status shown clearly.
- Connection state machine visible in UI.
- No hidden processes, no silent failures.

### Security by Default
- All sessions are encrypted end-to-end. No exceptions.
- Key fingerprints displayed for verification.
- No plaintext transport mode exists.
- Private keys never leave the device.

---

## 3. Visual Branding

### Color Palette

**Primary:** Deep indigo (#4F46E5) → Vibrant purple (#7C3AED) gradient
**Surface:** Near-black (#0F0F12) with subtle blue tint
**Text:** White (#FAFAFA) primary, muted (#A1A1AA) secondary
**Success:** Emerald (#10B981)
**Warning:** Amber (#F59E0B)
**Error:** Rose (#F43F5E)

### Typography
- **Headings:** Inter (700) — geometric, clean
- **Body:** Inter (400) — readable, modern
- **Code:** JetBrains Mono — developer-friendly
- **Sizes:** 12px base, 14px body, 16-24px headings

### Layout
- Generous whitespace. Let content breathe.
- Cards with subtle borders, not shadows.
- Rounded corners (8px-12px).
- Consistent 8px grid system.

### Dark Theme (Default)
- Pure black backgrounds drain battery. Use #0F0F12.
- Subtle gradients for depth, not flat surfaces.
- Accent colors pop against dark backgrounds.
- No harsh whites. Use #FAFAFA for text.

### Light Theme
- Clean white (#FFFFFF) backgrounds.
- Muted accents, not neon.
- Same typography and spacing as dark.

---

## 4. Component Patterns

### Device Card
```
┌─────────────────────────────────┐
│ [📱] Pixel 8 Pro      [USB] ●  │
│      Android 14                 │
│                                 │
│      [  Connect  ]              │
└─────────────────────────────────┘
```
- Status dot: green=available, yellow=connecting, red=error
- Badge: USB or WiFi
- Single primary action: Connect/View/Disconnect

### Mirror View Toolbar
```
┌─────────────────────────────────────────────────────┐
│ Pixel 8 Pro [Android] │ 12ms │ 8.2 Mbps │ ⚙️ 🔒 ✕ │
└─────────────────────────────────────────────────────┘
```
- Auto-hides after 3s. Reappears on mouse move.
- Always shows latency and encryption status.

### Security Panel
```
┌─────────────────────────────────┐
│ 🔒 End-to-End Encrypted        │
│                                 │
│ Key Fingerprint:                │
│ apple banana cherry             │
│ date elder fig                  │
│                                 │
│ [Copy] [Verify on Device]       │
└─────────────────────────────────┘
```

---

## 5. Error Handling

### User-Facing Errors
- **Never** show raw error messages.
- **Always** suggest a fix or next step.
- **Format:** "What happened. What to do."

**Good:**
> Connection lost. Check that your device is still plugged in, then try again.

**Bad:**
> Error: ECONNREFUSED 127.0.0.1:7100

### Loading States
- Use skeleton screens, not spinners.
- Show progress when determinate.
- Never block the UI for background tasks.

### Empty States
- Illustration + explanation + CTA.
- No blank screens. Always guide the user.

---

## 6. Icons & Illustrations

### Icons
- Lucide React — consistent, minimal, MIT licensed.
- 16px for inline, 24px for actions, 32px for section headers.
- Stroke width: 1.5px (consistent with Lucide).

### Illustrations
- Simple line art, not photorealistic.
- Use brand gradient for accents.
- Animated SVGs for empty states (lottie optional).

---

## 7. Motion & Animation

### Principles
- Purposeful, not decorative.
- Fast (150-300ms). Never block interaction.
- Consistent easing: ease-out for entrances, ease-in for exits.

### Transitions
- State changes: 150ms ease-out
- Page transitions: 200ms ease-in-out
- Hover effects: 100ms ease
- Tooltips: 200ms delay before showing

### Micro-Interactions
- Button press: scale(0.98) for 100ms
- Status dot: pulse animation for "connecting"
- Latency badge: color transition on threshold change

---

## 8. Accessibility

### Requirements
- WCAG 2.1 AA compliance minimum.
- Keyboard navigation for all interactive elements.
- Focus indicators visible (2px solid accent).
- Screen reader labels on all icons.
- Color contrast ratio ≥ 4.5:1 for text.

### Keyboard Shortcuts
- Tab: navigate forward
- Shift+Tab: navigate backward
- Enter/Space: activate buttons
- Escape: close modals, exit full-screen
- Arrow keys: navigate within groups

---

## 9. Documentation Standards

### User Guides
- Step-by-step with screenshots.
- "Quick Start" under 5 minutes.
- Troubleshooting section for each feature.

### Video Tutorials
- Under 3 minutes per topic.
- Screen recordings with narration.
- Captions and transcripts required.

### Developer Docs
- README: project overview, quickstart, build instructions.
- CONTRIBUTING: code style, PR process, architecture overview.
- API Reference: auto-generated from code comments.
- Architecture: system diagram, data flow, security model.

---

## 10. Platform-Specific Guidelines

### macOS
- Native window controls (traffic lights).
- Menu bar integration.
- Follow Apple HIG for dialogs and alerts.

### Windows
- Native title bar controls.
- System tray integration.
- Follow Fluent Design principles.

### Linux
- Desktop-agnostic. Works on GNOME, KDE, XFCE.
- Respect system theme when possible.
- AppImage, .deb, .rpm packages.

---

## 11. Release Communication

### Changelog
- Keep a Changelog format.
- Categorized: Added, Changed, Fixed, Removed.
- Link to issues/PRs where relevant.

### Release Notes
- One-line summary of the release.
- Bulleted list of user-facing changes.
- Migration notes if breaking changes.

### Social Media
- Short, punchy announcements.
- GIF demos > screenshots.
- Focus on user benefit, not technical implementation.
