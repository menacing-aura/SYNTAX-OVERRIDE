import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { loader } from "@monaco-editor/react";
import App from "./App";
import "./styles.css";
import "./run-center.css";
import "./radar.css";
import "./timeshift.css";

loader.config({ paths: { vs: "/monaco/vs" } });

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>
);
