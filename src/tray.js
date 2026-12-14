const invoke = window.__TAURI__?.core.invoke;
const listen = window.__TAURI__?.event.listen;
const root = document.getElementById("tray-root");
const error = document.getElementById("tray-error");
const groups = ["language", "theme", "startup", "settings"];
const triggers = {
    settings: document.getElementById("settings-trigger"),
    startup: document.getElementById("startup-trigger"),
    language: document.getElementById("language-trigger"),
    theme: document.getElementById("theme-trigger")
};
const menus = {
    settings: document.getElementById("settings-menu"),
    startup: document.getElementById("startup-menu"),
    language: document.getElementById("language-menu"),
    theme: document.getElementById("theme-menu")
};
let current;
let openMenu;
let hoverTimer = 0;
let acting = false;
function items(panel) {
    return [
        ...panel.querySelectorAll("button:not(:disabled):not([hidden]), input[type=range]")
    ];
}
function showSubmenu(next, focus = false) {
    window.clearTimeout(hoverTimer);
    root.classList.toggle("covered", !!next && current?.side === "overlay");
    for (const name of groups) {
        const expanded = name === next;
        triggers[name].setAttribute("aria-expanded", String(expanded));
        menus[name].hidden = !expanded;
    }
    openMenu = next;
    if (!next) return;
    alignSubmenu(next);
    if (focus) items(menus[next])[0]?.focus();
}
function leaveSubmenu() {
    const trigger = openMenu && triggers[openMenu];
    showSubmenu();
    if (trigger) trigger.focus();
}
function alignSubmenu(name) {
    if (current?.side === "overlay") {
        menus[name].style.top = "";
        return;
    }
    const pad = root.offsetTop;
    const top = Math.max(pad, Math.min(triggers[name].getBoundingClientRect().top, window.innerHeight - pad - menus[name].offsetHeight));
    menus[name].style.top = top + "px";
}
window.addEventListener("resize", ()=>{
    if (openMenu) alignSubmenu(openMenu);
});
const pin = document.getElementById("pin");
const opacitySlider = document.getElementById("opacity");
function syncSettings() {
    pin.setAttribute("aria-checked", String(preference("pin")));
    opacitySlider.value = preference("transparency");
    document.getElementById("opacity-value").textContent = opacitySlider.value + "%";
}
pin.addEventListener("click", async () => {
    const enabled = !preference("pin");
    try {
        if (invoke) await invoke("set_pinned", {enabled});
        savePreference("pin", enabled);
        syncSettings();
    } catch {
        error.textContent = t("操作未完成，请重试。");
        error.hidden = false;
    }
});
opacitySlider.addEventListener("input", () => {
    savePreference("transparency", opacitySlider.value);
    syncSettings();
});

function prepare(view) {
    current = view;
    for (const button of root.querySelectorAll("[data-action=open],[data-action=mini]")) {
        button.hidden = !!view.context;
    }
    syncSettings();
    triggers.startup.disabled = !view.startup;
    acting = false;
    showSubmenu();
    error.hidden = true;
    syncPreferences();
    document.documentElement.dataset.side = view.side;
    document.documentElement.style.setProperty("--main-width", view.width + "px");
    for (const name of groups) {
        menus[name].querySelector(".submenu-back").hidden = view.side !== "overlay";
        for (const item of menus[name].querySelectorAll("[data-value]")){
            item.setAttribute("aria-checked", String(item.dataset.value === (name === "startup" ? view.startup : preference(name))));
        }
    }
    root.focus({
        preventScroll: true
    });
    if (invoke) void invoke("tray_present", {
        ticket: view.ticket
    }).catch(()=>{});
}
async function activate(kind, value) {
    if (!current || acting) return;
    const { ticket } = current;
    acting = true;
    try {
        if (kind === "language" || kind === "theme") {
            savePreference(kind, value);
            kind = "dismiss";
        }
        if (invoke) await invoke("tray_action", {ticket, kind, value: kind === "startup" ? value : null});
        else prepare(kind === "startup" ? {...current,startup:value} : current);
    } catch  {
        if (current?.ticket === ticket) {
            error.textContent = t("操作未完成，请重试。");
            error.hidden = false;
        }
    } finally{
        if (current?.ticket === ticket) acting = false;
    }
}
for (const item of document.querySelectorAll("[data-action]")){
    item.addEventListener("click", ()=>{
        void activate(item.dataset.action, item.dataset.value);
    });
}
for (const item of root.querySelectorAll("button")){
    const submenu = item.dataset.submenu;
    item.addEventListener("pointerenter", (event)=>{
        if (event.pointerType !== "mouse") return;
        window.clearTimeout(hoverTimer);
        hoverTimer = window.setTimeout(()=>showSubmenu(submenu), 120);
    });
    item.addEventListener("pointerleave", ()=>window.clearTimeout(hoverTimer));
    if (submenu) {
        item.addEventListener("click", (event)=>{
            showSubmenu(submenu, event.detail === 0 || current?.side === "overlay");
        });
    }
}
for (const menu of Object.values(menus)){
    menu.addEventListener("pointerenter", ()=>window.clearTimeout(hoverTimer));
    menu.querySelector(".submenu-back").addEventListener("click", leaveSubmenu);
}
document.addEventListener("pointerdown", (event)=>{
    if (event.target instanceof Element && !event.target.closest(".tray-panel")) void activate("dismiss");
});
document.addEventListener("contextmenu", (event)=>event.preventDefault());
document.addEventListener("keydown", (event)=>{
    const active = document.activeElement;
    const inside = openMenu && (menus[openMenu].contains(active) || current?.side === "overlay");
    const key = event.key;
    if (active === opacitySlider && !["Escape", "Tab"].includes(key)) return;
    const outward = current?.side === "left" ? "ArrowLeft" : "ArrowRight";
    const inward = outward === "ArrowLeft" ? "ArrowRight" : "ArrowLeft";
    if (key === "Escape" || openMenu && inside && key === inward) {
        if (openMenu) {
            leaveSubmenu();
        } else {
            void activate("dismiss");
        }
    } else if (!inside && (key === outward || key === "ArrowRight")) {
        const next = active?.dataset.submenu;
        if (!next) return;
        showSubmenu(next, true);
    } else if ([
        "ArrowDown",
        "ArrowUp",
        "Tab",
        "Home",
        "End"
    ].includes(key)) {
        const group = items(inside && openMenu ? menus[openMenu] : root);
        if (!inside && openMenu) showSubmenu();
        const index = group.indexOf(active);
        const step = key === "ArrowUp" || key === "Tab" && event.shiftKey ? -1 : 1;
        const next = key === "Home" ? 0 : key === "End" ? group.length - 1 : (Math.max(index, step === -1 ? 0 : -1) + step + group.length) % group.length;
        group[next]?.focus();
    } else {
        return;
    }
    event.preventDefault();
});
if (listen) void listen("tray-menu-prepare", (event)=>prepare(event.payload)).then(()=>invoke("tray_ready")).catch(()=>{});
else prepare({ticket: 1, startup: "off", side: "right", width: 192});
