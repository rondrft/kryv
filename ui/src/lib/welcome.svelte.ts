import { TourMemory } from "./tour";
import { vault } from "./vault.svelte";

const memory = new TourMemory(localStorage);

/** Whether the welcome tour is on the screen. */
class Welcome {
  isOpen = $state(false);
  /** The tour ended with a request to add a folder, which the projects screen takes up. */
  wantsFolder = $state(false);

  /** A new vault was set up, so the tour appears the first time the vault opens. */
  offer() {
    memory.offer();
  }

  showIfPending() {
    if (memory.isPending) this.isOpen = true;
  }

  replay() {
    this.isOpen = true;
  }

  close(addFolder = false) {
    memory.seen();
    this.isOpen = false;
    this.wantsFolder = addFolder;
    // The tour can be replayed from another screen.
    if (addFolder) vault.screen = { name: "projects" };
  }
}

export const welcome = new Welcome();
