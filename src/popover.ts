import { mount } from "svelte";
import "./app.css";
import Popover from "./Popover.svelte";

document.documentElement.dataset.motion = matchMedia("(prefers-reduced-motion: reduce)").matches
  ? "off"
  : "full";

const app = mount(Popover, { target: document.getElementById("app")! });
export default app;
