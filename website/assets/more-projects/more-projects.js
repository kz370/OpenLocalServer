/* "Check my other projects" section. Self-contained and reusable.
 *
 * To use on another site:
 *   1. Copy this whole folder (more-projects/) anywhere on that site.
 *   2. Put <div data-more-projects data-current="OpenLocalDictation"></div> where
 *      the section should appear.
 *   3. Add <script src="path/to/more-projects/more-projects.js" defer></script>.
 *
 * data-current  repo name of the site it is on; that project is left out of the list.
 * data-title    optional heading override.
 *
 * Styles are injected by this file and read the host site's CSS variables
 * (--bg, --surface, --fg, --fg-muted, --primary, --line, --radius-lg, --sans)
 * with dark fallbacks, so it works on a site that defines none of them.
 * Icons are resolved next to this script, so the folder can be moved freely.
 *
 * To add a project: append one object to PROJECTS and drop its webp icon in
 * this folder. Keep GitHub-hosted names exact. */
(function () {
  "use strict";

  var PROJECTS = [
    {
      repo: "OpenLocalServer",
      name: "Open Local Server",
      blurb:
        "Local dev environment manager for Windows: runtimes, sites, databases, trusted HTTPS, Docker and an MCP server.",
      icon: "open-local-server.webp",
      site: "https://kz370.github.io/OpenLocalServer/",
      github: "https://github.com/kz370/OpenLocalServer",
    },
    {
      repo: "OpenLocalDictation",
      name: "Open Local Dictation",
      blurb:
        "Hold a key, speak, and the text appears in the app you were using. Whisper runs on your PC; nothing leaves it.",
      icon: "open-local-dictation.webp",
      site: "https://kz370.github.io/OpenLocalDictation/",
      github: "https://github.com/kz370/OpenLocalDictation",
    },
    {
      repo: "OpenLocalAssistant",
      name: "Open Local Assistant",
      blurb:
        "Free, private desktop AI assistant for Windows. Chat, voice, hands-free calls and dictation, local with LM Studio or hosted.",
      icon: "open-local-assistant.webp",
      site: "https://kz370.github.io/OpenLocalAssistant/",
      github: "https://github.com/kz370/OpenLocalAssistant",
    },
  ];

  var script = document.currentScript;
  var base = script && script.src ? script.src.replace(/[^/]*$/, "") : "";

  var CSS = [
    ".omp{padding-block:clamp(48px,6vw,72px)}",
    ".omp__wrap{width:min(100% - 48px,var(--maxw,1180px));margin-inline:auto;font-family:var(--sans,system-ui,sans-serif);color:var(--fg,#f1f3f3)}",
    ".omp__eyebrow{display:inline-flex;align-items:center;gap:8px;font-size:12px;font-weight:600;letter-spacing:.1em;text-transform:uppercase;color:var(--primary,#5fd4b0);margin-bottom:14px}",
    ".omp__eyebrow::before{content:'';width:6px;height:6px;border-radius:2px;background:currentColor}",
    ".omp__title{margin:0;font-size:clamp(24px,3vw,32px);line-height:1.2;letter-spacing:-.02em}",
    ".omp__lead{margin:12px 0 0;max-width:60ch;color:var(--fg-muted,#a3adad);font-size:16px}",
    ".omp__grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr));gap:18px;margin-top:clamp(28px,4vw,40px)}",
    ".omp__card{display:flex;flex-direction:column;gap:14px;padding:22px;border:1px solid var(--line,rgba(255,255,255,.1));border-radius:var(--radius-lg,16px);background:var(--surface,#1e2323);transition:border-color .22s,transform .22s}",
    ".omp__card:hover{border-color:var(--primary,#5fd4b0);transform:translateY(-3px)}",
    ".omp__head{display:flex;align-items:center;gap:14px}",
    ".omp__icon{width:48px;height:48px;border-radius:12px;flex:none;object-fit:contain}",
    ".omp__name{margin:0;font-size:17px;letter-spacing:-.02em}",
    ".omp__blurb{margin:0;color:var(--fg-muted,#a3adad);font-size:14.5px;line-height:1.55;flex:1}",
    ".omp__links{display:flex;flex-wrap:wrap;gap:10px}",
    ".omp__link{display:inline-flex;align-items:center;justify-content:center;width:38px;height:38px;border-radius:9px;border:1px solid var(--line,rgba(255,255,255,.16));color:var(--fg-muted,#a3adad);text-decoration:none;transition:border-color .22s,color .22s}",
    ".omp__link svg{width:19px;height:19px}",
    ".omp__link:hover{border-color:var(--primary,#5fd4b0);color:var(--primary,#5fd4b0)}",
    ".omp__link:focus-visible{outline:2px solid var(--primary,#5fd4b0);outline-offset:2px}",
    "@media (prefers-reduced-motion:reduce){.omp__card{transition:none}.omp__card:hover{transform:none}}",
  ].join("\n");

  function el(tag, cls, text) {
    var node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text) node.textContent = text;
    return node;
  }

  var SVG_NS = "http://www.w3.org/2000/svg";
  var ICONS = {
    github: {
      fill: true,
      d: "M12 .5a12 12 0 0 0-3.8 23.4c.6.1.8-.3.8-.6v-2c-3.3.7-4-1.6-4-1.6-.6-1.4-1.4-1.8-1.4-1.8-1-.7 0-.7 0-.7 1.2.1 1.8 1.2 1.8 1.2 1 1.8 2.7 1.3 3.4 1 .1-.8.4-1.3.7-1.6-2.7-.3-5.5-1.3-5.5-5.9 0-1.3.5-2.4 1.2-3.2 0-.4-.5-1.6.2-3.2 0 0 1-.3 3.3 1.2a11.5 11.5 0 0 1 6 0C17.3 4.7 18.3 5 18.3 5c.7 1.6.2 2.8.1 3.2.8.8 1.2 1.9 1.2 3.2 0 4.6-2.8 5.6-5.5 5.9.4.4.8 1.1.8 2.2v3.3c0 .3.2.7.8.6A12 12 0 0 0 12 .5",
    },
    website: {
      fill: false,
      d: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Z M3 12h18 M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3Z",
    },
  };

  function icon(kind) {
    var def = ICONS[kind];
    var svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("focusable", "false");
    if (def.fill) {
      svg.setAttribute("fill", "currentColor");
    } else {
      svg.setAttribute("fill", "none");
      svg.setAttribute("stroke", "currentColor");
      svg.setAttribute("stroke-width", "2");
      svg.setAttribute("stroke-linecap", "round");
      svg.setAttribute("stroke-linejoin", "round");
    }
    var path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", def.d);
    svg.appendChild(path);
    return svg;
  }

  // Icon-only link; the name is kept for screen readers and the hover tooltip.
  function link(href, kind, label) {
    var a = el("a", "omp__link");
    a.href = href;
    a.target = "_blank";
    a.rel = "noopener noreferrer";
    a.title = label;
    a.setAttribute("aria-label", label);
    a.appendChild(icon(kind));
    return a;
  }

  function render(mount) {
    var current = (mount.dataset.current || "").toLowerCase();
    var list = PROJECTS.filter(function (p) {
      return p.repo.toLowerCase() !== current;
    });
    if (!list.length) return;

    var wrap = el("div", "omp__wrap");
    wrap.appendChild(el("div", "omp__eyebrow", "More from the same author"));
    wrap.appendChild(
      el("h2", "omp__title", mount.dataset.title || "Check my other projects")
    );
    wrap.appendChild(
      el(
        "p",
        "omp__lead",
        "Free, open-source Windows apps that run on your own PC."
      )
    );

    var grid = el("div", "omp__grid");
    list.forEach(function (p) {
      var card = el("article", "omp__card");
      var head = el("div", "omp__head");
      var img = el("img", "omp__icon");
      img.src = base + p.icon;
      img.alt = "";
      img.width = 48;
      img.height = 48;
      img.loading = "lazy";
      head.appendChild(img);
      head.appendChild(el("h3", "omp__name", p.name));
      card.appendChild(head);
      card.appendChild(el("p", "omp__blurb", p.blurb));
      var links = el("div", "omp__links");
      if (p.site) links.appendChild(link(p.site, "website", p.name + " website"));
      links.appendChild(link(p.github, "github", p.name + " on GitHub"));
      card.appendChild(links);
      grid.appendChild(card);
    });
    wrap.appendChild(grid);

    mount.classList.add("omp");
    mount.appendChild(wrap);
  }

  function init() {
    var mounts = document.querySelectorAll("[data-more-projects]");
    if (!mounts.length) return;
    var style = document.createElement("style");
    style.textContent = CSS;
    document.head.appendChild(style);
    Array.prototype.forEach.call(mounts, render);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
