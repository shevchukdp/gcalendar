import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";

// motion tier per DESIGN.md: full | minimal | off
const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
document.documentElement.dataset.motion = reduced ? "off" : "full";

const app = mount(App, { target: document.getElementById("app")! });
export default app;
