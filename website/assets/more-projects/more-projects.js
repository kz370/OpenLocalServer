/* "More from me" compact strip & header dropdown. Self-contained and reusable.
 *
 * To use on another site:
 *   1. Copy this whole folder (more-projects/) anywhere on that site.
 *   2. Put <div data-more-projects data-current="OpenLocalDictation"></div> where
 *      the strip should appear.
 *   3. Add <script src="path/to/more-projects/more-projects.js" defer></script>.
 *
 * data-current  repo name of the site it is on; that project is left out of the list.
 * data-title    optional label override (default "More from me").
 *
 * Navigation drop-down (same PROJECTS list, icon on the left, name on the right): put
 *   <div data-projects-menu data-current="OpenLocalDictation"></div>
 * (or an <li> with the same attributes) inside the site's nav. data-label sets
 * the button text (default "My projects"). Opens on click; closes on Escape,
 * outside click, or when focus leaves it. Scrolls after ~6 items.
 *
 * Styles are injected by this file and read the host site's CSS variables
 * (--surface, --fg, --fg-muted, --primary, --line, --radius-lg, --sans, --maxw)
 * with light and dark fallbacks, so it works on a site that defines none of them.
 * Icons are resolved next to this script, so the folder can be moved freely.
 *
 * To add a project: append one object to PROJECTS (with a ~6-word tagline) and
 * drop its webp icon in this folder. Keep GitHub-hosted names exact. */
(function () {
  "use strict";

  var MAX_VISIBLE = 4;
  var ALL_PROJECTS_URL = "https://github.com/kz370?tab=repositories";

  var PROJECTS = [
    {
      repo: "OpenLocalServer",
      name: "Open Local Server",
      tagline: "Windows dev runtimes, databases and HTTPS",
      icon: "open-local-server.webp",
      site: "https://kz370.github.io/OpenLocalServer/",
      github: "https://github.com/kz370/OpenLocalServer",
    },
    {
      repo: "OpenLocalDictation",
      name: "Open Local Dictation",
      tagline: "Offline Whisper voice dictation for Windows",
      icon: "open-local-dictation.webp",
      site: "https://kz370.github.io/OpenLocalDictation/",
      github: "https://github.com/kz370/OpenLocalDictation",
    },
    {
      repo: "OpenLocalAssistant",
      name: "Open Local Assistant",
      tagline: "Private desktop AI chat and voice",
      icon: "open-local-assistant.webp",
      site: "https://kz370.github.io/OpenLocalAssistant/",
      github: "https://github.com/kz370/OpenLocalAssistant",
    },
    {
      repo: "OpenCargoManager",
      name: "Open Cargo Manager",
      tagline: "Inspect and clean Rust disk usage",
      icon: "open-cargo-manager.webp",
      site: "https://kz370.github.io/OpenCargoManager/",
      github: "https://github.com/kz370/OpenCargoManager",
    },
  ];

  var script = document.currentScript;
  var base = script && script.src ? script.src.replace(/[^/]*$/, "") : "";

  var CSS = [
    ".omp,.omp-menu{--omp-fg:#f1f3f3;--omp-muted:#a3adad;--omp-surface:#1e2323;--omp-line:rgba(255,255,255,.12);--omp-primary:#5fd4b0;--omp-hover:rgba(255,255,255,.07);--omp-shadow:0 18px 44px rgba(0,0,0,.5);font-family:var(--sans,system-ui,-apple-system,sans-serif);color:var(--fg,var(--omp-fg))}",
    "@media (prefers-color-scheme:light){.omp,.omp-menu{--omp-fg:#1d1c1a;--omp-muted:#5b574f;--omp-surface:#ffffff;--omp-line:rgba(0,0,0,.12);--omp-primary:#0f766e;--omp-hover:rgba(0,0,0,.055);--omp-shadow:0 14px 36px rgba(15,35,30,.14)}}",
    ".omp{padding-block:18px}",
    ".omp__wrap{width:min(100% - 48px,var(--maxw,1180px));margin-inline:auto;display:flex;flex-wrap:wrap;align-items:center;gap:8px 18px}",
    ".omp__label{flex:none;font-size:12px;font-weight:600;letter-spacing:.06em;text-transform:uppercase;color:var(--fg-muted,var(--omp-muted));margin:0;white-space:nowrap}",
    ".omp__list{display:flex;flex-wrap:wrap;align-items:center;gap:4px 8px;flex:1 1 auto;min-width:0}",
    ".omp__item{display:flex;align-items:center;gap:10px;padding:7px 10px;border-radius:10px;color:var(--fg,var(--omp-fg));text-decoration:none;transition:background-color .16s ease;min-width:0}",
    ".omp__item:hover{background:var(--omp-hover);background:color-mix(in srgb,var(--fg,var(--omp-fg)) 7%,transparent);color:var(--fg,var(--omp-fg));text-decoration:none}",
    ".omp__item:focus-visible{outline:2px solid var(--primary,var(--omp-primary));outline-offset:2px}",
    ".omp__icon{width:32px;height:32px;border-radius:8px;flex:none;object-fit:contain;display:block}",
    ".omp__text{display:flex;flex-direction:column;gap:1px;min-width:0;line-height:1.25}",
    ".omp__name{font-size:14px;font-weight:600;letter-spacing:-.01em;color:var(--fg,var(--omp-fg))}",
    ".omp__tag{font-size:12.5px;color:var(--fg-muted,var(--omp-muted))}",
    ".omp__all{display:inline-flex;align-items:center;gap:4px;padding:7px 10px;border-radius:10px;font-size:13px;font-weight:600;color:var(--fg-muted,var(--omp-muted));text-decoration:none;white-space:nowrap;transition:background-color .16s ease,color .16s ease}",
    ".omp__all:hover{background:var(--omp-hover);background:color-mix(in srgb,var(--fg,var(--omp-fg)) 7%,transparent);color:var(--fg,var(--omp-fg));text-decoration:none}",
    ".omp__all:focus-visible{outline:2px solid var(--primary,var(--omp-primary));outline-offset:2px}",
    "@media (max-width:640px){.omp{padding-block:16px}.omp__wrap{width:min(100% - 36px,var(--maxw,1180px));flex-direction:column;align-items:stretch;gap:8px}.omp__list{flex-direction:column;align-items:stretch;gap:2px}.omp__item,.omp__all{min-height:44px;padding:8px 10px;box-sizing:border-box}}",
    ".omp-menu{position:relative;display:inline-block;list-style:none}",
    ".omp-menu__btn{display:inline-flex;align-items:center;gap:6px;margin:0;padding:7px 10px;border:0;border-radius:7px;background:none;color:var(--fg-muted,var(--omp-muted));font:inherit;font-size:14px;font-weight:500;line-height:1.4;cursor:pointer;white-space:nowrap;transition:color .16s ease,background-color .16s ease}",
    ".omp-menu__btn:hover,.omp-menu__btn[aria-expanded=true]{color:var(--fg,var(--omp-fg));background:var(--omp-hover);background:color-mix(in srgb,var(--fg,var(--omp-fg)) 6%,transparent)}",
    ".omp-menu__btn:focus-visible,.omp-menu .omp-menu__item:focus-visible{outline:2px solid var(--primary,var(--omp-primary));outline-offset:2px}",
    ".omp-menu__chev{width:14px;height:14px;flex:none;transition:transform .18s ease}",
    ".omp-menu__btn[aria-expanded=true] .omp-menu__chev{transform:rotate(180deg)}",
    ".omp-menu__panel{position:absolute;right:0;top:calc(100% + 8px);z-index:60;min-width:250px;max-height:288px;overflow-y:auto;overscroll-behavior:contain;padding:6px;border:1px solid var(--line,var(--omp-line));border-radius:var(--radius-lg,14px);background:var(--surface-solid,var(--surface,var(--omp-surface)));box-shadow:var(--omp-shadow)}",
    ".omp-menu__panel[hidden]{display:none}",
    ".omp-menu .omp-menu__item{display:flex;align-items:center;gap:12px;min-height:44px;padding:8px 10px;border-radius:9px;color:var(--fg,var(--omp-fg));font-size:14.5px;font-weight:600;line-height:1.3;text-decoration:none;white-space:nowrap;box-sizing:border-box;transition:background-color .16s ease}",
    ".omp-menu .omp-menu__item:hover{background:var(--omp-hover);background:color-mix(in srgb,var(--fg,var(--omp-fg)) 7%,transparent);color:var(--fg,var(--omp-fg));text-decoration:none}",
    ".omp-menu__icon{width:28px;height:28px;border-radius:7px;flex:none;object-fit:contain;display:block}",
    "@media (max-width:860px){.omp-menu{display:block}.omp-menu__btn{width:100%;justify-content:space-between}.omp-menu__panel{position:static;margin-top:4px;box-shadow:none;min-width:0}}",
    "@media (prefers-reduced-motion:reduce){.omp__item,.omp__all,.omp-menu__btn,.omp-menu__chev,.omp-menu__item{transition:none}}",
  ].join("\n");

  function el(tag, cls, text) {
    var node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text) node.textContent = text;
    return node;
  }

  function filteredProjects(current) {
    var key = (current || "").toLowerCase();
    return PROJECTS.filter(function (p) {
      return p.repo.toLowerCase() !== key;
    });
  }

  function render(mount) {
    var all = filteredProjects(mount.dataset.current);
    if (!all.length) return;

    var visible = all.slice(0, MAX_VISIBLE);
    var hasMore = all.length > MAX_VISIBLE;

    var wrap = el("div", "omp__wrap");
    var label = el("p", "omp__label", mount.dataset.title || "More from me");
    wrap.appendChild(label);

    var list = el("div", "omp__list");
    visible.forEach(function (p) {
      var a = el("a", "omp__item");
      a.href = p.site || p.github;
      a.target = "_blank";
      a.rel = "noopener noreferrer";

      var img = el("img", "omp__icon");
      img.src = base + p.icon;
      img.alt = "";
      img.width = 32;
      img.height = 32;
      img.loading = "lazy";
      a.appendChild(img);

      var text = el("span", "omp__text");
      text.appendChild(el("span", "omp__name", p.name));
      if (p.tagline) text.appendChild(el("span", "omp__tag", p.tagline));
      a.appendChild(text);

      list.appendChild(a);
    });

    if (hasMore) {
      var more = el("a", "omp__all", "All projects \u2192");
      more.href = ALL_PROJECTS_URL;
      more.target = "_blank";
      more.rel = "noopener noreferrer";
      list.appendChild(more);
    }

    wrap.appendChild(list);
    mount.classList.add("omp");
    mount.appendChild(wrap);
  }

  function renderMenu(mount) {
    var list = filteredProjects(mount.dataset.current);
    if (!list.length) return;

    var id = "omp-menu-" + (renderMenu.n = (renderMenu.n || 0) + 1);
    mount.classList.add("omp-menu");

    var btn = el("button", "omp-menu__btn", mount.dataset.label || "My projects");
    btn.type = "button";
    btn.setAttribute("aria-expanded", "false");
    btn.setAttribute("aria-controls", id);

    var NS = "http://www.w3.org/2000/svg";
    var chev = document.createElementNS(NS, "svg");
    chev.setAttribute("class", "omp-menu__chev");
    chev.setAttribute("viewBox", "0 0 24 24");
    chev.setAttribute("fill", "none");
    chev.setAttribute("stroke", "currentColor");
    chev.setAttribute("stroke-width", "2");
    chev.setAttribute("stroke-linecap", "round");
    chev.setAttribute("stroke-linejoin", "round");
    chev.setAttribute("aria-hidden", "true");
    var path = document.createElementNS(NS, "path");
    path.setAttribute("d", "m6 9 6 6 6-6");
    chev.appendChild(path);
    btn.appendChild(chev);

    var panel = el("div", "omp-menu__panel");
    panel.id = id;
    panel.hidden = true;
    list.forEach(function (p) {
      var a = el("a", "omp-menu__item");
      a.href = p.site || p.github;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      var img = el("img", "omp-menu__icon");
      img.src = base + p.icon;
      img.alt = "";
      img.width = 28;
      img.height = 28;
      a.appendChild(img);
      a.appendChild(el("span", "", p.name));
      panel.appendChild(a);
    });

    function set(open) {
      panel.hidden = !open;
      btn.setAttribute("aria-expanded", open ? "true" : "false");
    }
    btn.addEventListener("click", function (e) {
      e.stopPropagation();
      set(panel.hidden);
    });
    document.addEventListener("click", function (e) {
      if (!mount.contains(e.target)) set(false);
    });
    mount.addEventListener("keydown", function (e) {
      if (e.key === "Escape" && !panel.hidden) {
        set(false);
        btn.focus();
      }
    });
    mount.addEventListener("focusout", function (e) {
      if (e.relatedTarget && !mount.contains(e.relatedTarget)) set(false);
    });

    mount.appendChild(btn);
    mount.appendChild(panel);
  }

  function init() {
    var mounts = document.querySelectorAll("[data-more-projects]");
    var menus = document.querySelectorAll("[data-projects-menu]");
    if (!mounts.length && !menus.length) return;
    if (!document.getElementById("omp-styles")) {
      var style = document.createElement("style");
      style.id = "omp-styles";
      style.textContent = CSS;
      document.head.appendChild(style);
    }
    Array.prototype.forEach.call(mounts, render);
    Array.prototype.forEach.call(menus, renderMenu);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
