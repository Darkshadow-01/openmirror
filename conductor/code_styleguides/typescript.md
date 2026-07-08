# TypeScript Style Guide

---

## 1. Formatting

- Use Prettier with default settings.
- Line length: 100 characters max.
- Semi: always.
- Single quotes: always.

---

## 2. Naming Conventions

| Item | Convention | Example |
|------|------------|---------|
| Functions | camelCase | `calculateHash()` |
| Variables | camelCase | `sessionKey` |
| Constants | SCREAMING_SNAKE | `MAX_FRAME_SIZE` |
| Classes | PascalCase | `FrameCodec` |
| Interfaces | PascalCase | `Transport` |
| Enums | PascalCase | `ConnectionState` |
| Types | PascalCase | `FrameData` |
| Files | camelCase | `frameCodec.ts` |
| React Components | PascalCase | `DeviceCard.tsx` |

---

## 3. Code Organization

### File Structure
```typescript
// 1. Imports
import React from 'react';
import { useDeviceStore } from '../stores/deviceStore';

// 2. Types
interface DeviceCardProps {
  device: Device;
}

// 3. Component
export function DeviceCard({ device }: DeviceCardProps) {
  // Hooks
  // State
  // Effects
  // Handlers
  // Render
}
```

---

## 4. Type Safety

### Prefer Interfaces for Objects
```typescript
interface Device {
  id: string;
  name: string;
  platform: 'android' | 'ios';
}

// Use type for unions
type ConnectionStatus = 'disconnected' | 'connecting' | 'connected';
```

### Use Strict Mode
```json
{
  "compilerOptions": {
    "strict": true,
    "noImplicitAny": true,
    "strictNullChecks": true
  }
}
```

### Avoid
- `any` type
- Type assertions (`as Type`) unless necessary
- `@ts-ignore` or `@ts-expect-error`

---

## 5. React Patterns

### Functional Components
```typescript
import React from 'react';

interface Props {
  name: string;
}

export function Greeting({ name }: Props) {
  return <h1>Hello, {name}</h1>;
}
```

### Hooks
```typescript
export function useDevice(deviceId: string) {
  const [device, setDevice] = useState<Device | null>(null);
  const [loading, setLoading] = useState(true);
  
  useEffect(() => {
    fetchDevice(deviceId)
      .then(setDevice)
      .finally(() => setLoading(false));
  }, [deviceId]);
  
  return { device, loading };
}
```

### State Management (Zustand)
```typescript
import { create } from 'zustand';

interface DeviceStore {
  devices: Device[];
  addDevice: (device: Device) => void;
  removeDevice: (id: string) => void;
}

export const useDeviceStore = create<DeviceStore>((set) => ({
  devices: [],
  addDevice: (device) => set((state) => ({ 
    devices: [...state.devices, device] 
  })),
  removeDevice: (id) => set((state) => ({ 
    devices: state.devices.filter(d => d.id !== id) 
  })),
}));
```

---

## 6. Tauri IPC

### Type-Safe Commands
```typescript
import { invoke } from '@tauri-apps/api/core';

// Define types
interface ConnectResult {
  sessionId: string;
  deviceName: string;
}

// Call commands
export async function connectDevice(deviceId: string): Promise<ConnectResult> {
  return invoke<ConnectResult>('connect_device', { deviceId });
}
```

### Event Listeners
```typescript
import { listen } from '@tauri-apps/api/event';

useEffect(() => {
  const unlisten = listen<string>('connection-changed', (event) => {
    console.log('Connection state:', event.payload);
  });
  
  return () => { unlisten.then(fn => fn()); };
}, []);
```

---

## 7. Testing

### Unit Tests (Vitest)
```typescript
import { describe, it, expect } from 'vitest';
import { calculateHash } from './crypto';

describe('calculateHash', () => {
  it('returns consistent hash', () => {
    const input = new Uint8Array([1, 2, 3]);
    const hash1 = calculateHash(input);
    const hash2 = calculateHash(input);
    expect(hash1).toEqual(hash2);
  });
});
```

### Component Tests (React Testing Library)
```typescript
import { render, screen, fireEvent } from '@testing-library/react';
import { DeviceCard } from './DeviceCard';

it('calls onClick when clicked', () => {
  const onClick = vi.fn();
  render(<DeviceCard device={mockDevice} onClick={onClick} />);
  
  fireEvent.click(screen.getByText('Connect'));
  expect(onClick).toHaveBeenCalled();
});
```

---

## 8. Documentation

### JSDoc
```typescript
/**
 * Encrypts a frame using ChaCha20-Poly1305.
 * 
 * @param frame - The frame to encrypt
 * @param key - The session encryption key
 * @returns The encrypted frame with authentication tag
 * @throws {CryptoError} If encryption fails
 */
export function encryptFrame(frame: Frame, key: Uint8Array): Uint8Array {
  // ...
}
```

---

## 9. Security

### Input Validation
```typescript
function validateDeviceId(id: string): boolean {
  return /^[a-zA-Z0-9]{1,64}$/.test(id);
}
```

### Sensitive Data
- Never log API keys or tokens.
- Use environment variables for secrets.
- Clear sensitive data from memory when possible.

---

## 10. Performance

### Memoization
```typescript
const memoizedValue = useMemo(() => {
  return expensiveCalculation(data);
}, [data]);
```

### Lazy Loading
```typescript
const LazyComponent = React.lazy(() => import('./LazyComponent'));

function App() {
  return (
    <Suspense fallback={<Loading />}>
      <LazyComponent />
    </Suspense>
  );
}
```

### Virtualization
```typescript
import { useVirtualizer } from '@tanstack/react-virtual';

function DeviceList({ devices }: { devices: Device[] }) {
  const parentRef = useRef<HTMLDivElement>(null);
  
  const virtualizer = useVirtualizer({
    count: devices.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 80,
  });
  
  return (
    <div ref={parentRef} style={{ height: '400px', overflow: 'auto' }}>
      <div style={{ height: `${virtualizer.getTotalSize()}px` }}>
        {virtualizer.getVirtualItems().map((item) => (
          <DeviceCard key={item.key} device={devices[item.index]} />
        ))}
      </div>
    </div>
  );
}
```

---

## 11. Linting

### ESLint Configuration
```json
{
  "extends": [
    "eslint:recommended",
    "plugin:@typescript-eslint/recommended",
    "plugin:react/recommended",
    "plugin:react-hooks/recommended"
  ],
  "rules": {
    "@typescript-eslint/no-unused-vars": "error",
    "@typescript-eslint/no-explicit-any": "error",
    "react-hooks/rules-of-hooks": "error",
    "react-hooks/exhaustive-deps": "warn"
  }
}
```

---

## 12. Build & Tooling

### Vite Config
```typescript
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  build: {
    target: 'esnext',
    minify: 'esbuild',
  },
});
```

### Tailwind CSS
```typescript
// tailwind.config.js
export default {
  content: ['./src/**/*.{ts,tsx}'],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        primary: '#4F46E5',
      },
    },
  },
};
```
