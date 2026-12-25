import { listen } from "@tauri-apps/api/event";
import { api, type Updates } from "./api";
import { vault } from "./vault.svelte";

/** What is known about new versions of Kryv. */
class UpdateState {
  current = $state.raw<Updates | null>(null);

  async start() {
    await listen("updates-checked", () => this.refresh());
    await this.refresh();
  }

  async refresh() {
    const current = await vault.attempt(() => api.updates());
    if (current) this.current = current;
  }
}

export const updates = new UpdateState();
