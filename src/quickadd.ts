import { mount, unmount } from "svelte";
import "./app.css";
import QuickAdd from "./QuickAdd.svelte";
import { invoke } from "./lib/ipc";
import type { Locale } from "./lib/i18n";

document.documentElement.dataset.motion = matchMedia("(prefers-reduced-motion: reduce)").matches
  ? "off"
  : "full";

type AccountRow = { id: string; account_email: string; is_primary: boolean };

const target = document.getElementById("app")!;
const locale = ((document.documentElement.lang || "en").split("-")[0]) as Locale;
const accounts = await invoke<AccountRow[]>("accounts_list");

const app = mount(QuickAdd, {
  target,
  props: {
    locale,
    accounts,
    onDone: () => {
      unmount(app);
      // The standalone surface is hidden (not destroyed) so the tray/menu can
      // show it again; popover_hide hides the invoking webview window. Reload
      // after hiding so the next show mounts a fresh step-1 card.
      void invoke("popover_hide")
        .catch(() => {})
        .finally(() => location.reload());
    },
  },
});
export default app;
