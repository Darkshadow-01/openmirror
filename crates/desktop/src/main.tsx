import "./lib/tauri-shim";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles/globals.css";

// ponytail: StrictMode removed — causes double-mount in dev, which fires
// start_raw_session twice and creates session churn with the backend's
// SESSION_ACTIVE guard. Tauri backend owns session lifecycle, not React.
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <App />,
);
