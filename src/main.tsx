import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./App.css";
import { turnOffBrowserLeftovers } from "./browserLeftovers";

// In the installed app only. See browserLeftovers.ts.
if (import.meta.env.PROD) turnOffBrowserLeftovers();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
