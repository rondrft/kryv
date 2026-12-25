import { mount } from "svelte";
import App from "./App.svelte";
import { applyAppearance } from "./lib/appearance.svelte";
import { startWithoutSecrets } from "./lib/shield";
import { updates } from "./lib/updates.svelte";
import { vault } from "./lib/vault.svelte";
import "./styles.css";

/** The window is already on the screen, so the content cannot wait for ever. */
const LONGEST_WAIT = 2000;

applyAppearance();
startWithoutSecrets();
mount(App, { target: document.body });

void updates.start();

const fonts = document.fonts.load("16px 'Inter Variable'");
const isReady = Promise.allSettled([vault.start(), fonts]);
const isLate = new Promise((resolve) => setTimeout(resolve, LONGEST_WAIT));
void Promise.race([isReady, isLate]).then(() => document.body.classList.add("ready"));
