import React from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import App from "./App";
import CompactApp from "./CompactApp";

// The launch options choose the view (src-tauri/src/launch.rs). If the answer cannot be
// had, e.g. outside Tauri, the full view is shown as before.
async function launchView() {
  try {
    return await invoke("launch_view");
  } catch {
    return "full";
  }
}

launchView().then((view) => {
  ReactDOM.createRoot(document.getElementById("root")).render(
    <React.StrictMode>
      {view === "compact" ? <CompactApp /> : <App />}
    </React.StrictMode>,
  );
});
