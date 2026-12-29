import { mount } from "svelte";
import App from "./App.svelte";
import "./styles/theme.css";

document.documentElement.dataset.theme = "system";
document.addEventListener("contextmenu", (event) => event.preventDefault());

const app = mount(App, { target: document.getElementById("app")! });

export default app;
