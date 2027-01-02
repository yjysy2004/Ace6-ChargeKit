// SPDX-License-Identifier: GPL-2.0-only
// Zero-dependency browser-load & cross-module wiring smoke test for `产物/cvchg/webroot/js/*.js`.
// Loads scripts in exact `index.html` order inside a lightweight mock DOM `vm` context.

"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const WEBROOT = path.resolve(__dirname, "../../产物/cvchg/webroot");
const JS_DIR = path.join(WEBROOT, "js");
const INDEX_HTML = fs.readFileSync(path.join(WEBROOT, "index.html"), "utf8");

function extractScriptRefs(html) {
  const refs = [];
  const re = /<script\b[^>]*\bsrc="([^"]+)"[^>]*><\/script>/g;
  let m;
  while ((m = re.exec(html)) !== null) {
    refs.push(m[1]);
  }
  return refs;
}

function makeFakeElement(tag, id) {
  const attrs = new Map();
  const classes = new Set();
  const listeners = new Map();
  const el = {
    tagName: String(tag || "DIV").toUpperCase(),
    id: id || "",
    textContent: "",
    innerHTML: "",
    value: "",
    min: "",
    max: "",
    disabled: false,
    hidden: false,
    tabIndex: 0,
    offsetWidth: 80,
    offsetHeight: 40,
    scrollTop: 0,
    nodeValue: "",
    children: [],
    style: {
      setProperty() {}
    },
    classList: {
      add(...cs) { cs.forEach((c) => classes.add(c)); },
      remove(...cs) { cs.forEach((c) => classes.delete(c)); },
      toggle(c, force) {
        if (force === undefined) {
          if (classes.has(c)) { classes.delete(c); return false; }
          classes.add(c); return true;
        }
        if (force) classes.add(c); else classes.delete(c);
        return !!force;
      },
      contains(c) { return classes.has(c); }
    },
    set className(v) {
      classes.clear();
      String(v || "").split(/\s+/).filter(Boolean).forEach((c) => classes.add(c));
    },
    get className() { return [...classes].join(" "); },
    setAttribute(k, v) { attrs.set(k, String(v)); },
    getAttribute(k) { return attrs.has(k) ? attrs.get(k) : null; },
    removeAttribute(k) { attrs.delete(k); },
    addEventListener(ev, fn) {
      if (!listeners.has(ev)) listeners.set(ev, []);
      listeners.get(ev).push(fn);
    },
    removeEventListener() {},
    appendChild(child) { el.children.push(child); return child; },
    replaceChildren(...kids) { el.children = kids; },
    querySelector() { return null; },
    querySelectorAll() { return []; },
    contains() { return false; },
    blur() {},
    focus() {},
    getBoundingClientRect() { return { left: 0, top: 0, width: 320, height: 180, bottom: 180 }; },
    scrollTo(opts) { if (opts && typeof opts.top === "number") el.scrollTop = opts.top; }
  };
  return el;
}

function createMockBrowserContext() {
  const byId = new Map();
  const idRe = /\bid="([^"]+)"/g;
  let im;
  while ((im = idRe.exec(INDEX_HTML)) !== null) {
    byId.set(im[1], makeFakeElement("div", im[1]));
  }
  const htmlEl = makeFakeElement("html", "");
  const bodyEl = makeFakeElement("body", "");
  const doc = {
    documentElement: htmlEl,
    body: bodyEl,
    hidden: false,
    activeElement: null,
    fullscreenElement: null,
    getElementById(id) { return byId.get(id) || null; },
    querySelectorAll() { return []; },
    createElement(tag) { return makeFakeElement(tag, ""); },
    createElementNS(_ns, tag) { return makeFakeElement(tag, ""); },
    createDocumentFragment() { return makeFakeElement("fragment", ""); },
    createTextNode(t) { return { nodeValue: String(t || "") }; },
    addEventListener() {},
    removeEventListener() {}
  };
  const storage = new Map();
  const win = {
    document: doc,
    localStorage: {
      getItem(k) { return storage.has(k) ? storage.get(k) : null; },
      setItem(k, v) { storage.set(k, String(v)); }
    },
    navigator: {},
    console: { log() {}, warn() {}, error(...args) { throw new Error("console.error: " + args.join(" ")); } },
    requestAnimationFrame() { return 1; },
    cancelAnimationFrame() {},
    setTimeout() { return 1; },
    clearTimeout() {},
    setInterval() { return 1; },
    clearInterval() {},
    Date,
    Math,
    Number,
    String,
    Array,
    Object,
    RegExp,
    Promise,
    Error,
    isFinite
  };
  win.window = win;
  win.globalThis = win;
  return { ctx: vm.createContext(win), win, byId };
}

test("index.html script tags match webroot/js/*.js 1-to-1 with unified cache-buster", () => {
  assert.equal(fs.existsSync(path.join(WEBROOT, "app.js")), false, "legacy app.js must be removed");
  const refs = extractScriptRefs(INDEX_HTML);
  assert.ok(refs.length >= 10, "expected modular script list in index.html");

  const versions = new Set();
  const referencedFiles = [];
  for (const ref of refs) {
    const m = /^js\/([a-z0-9_-]+\.js)\?v=(\d+)$/.exec(ref);
    assert.ok(m, "unexpected script src format in index.html: " + ref);
    referencedFiles.push(m[1]);
    versions.add(m[2]);
    assert.equal(fs.existsSync(path.join(JS_DIR, m[1])), true, "missing script file: " + m[1]);
  }
  assert.equal(versions.size, 1, "all js/*.js script tags must share one ?v= version: " + [...versions]);
  const [jsVer] = [...versions];
  assert.ok(
    INDEX_HTML.includes(`href="style.css?v=${jsVer}"`),
    `style.css cache-buster must match js/*.js ?v=${jsVer}`
  );
  for (const deadId of ["inKp", "inKi", "inKd", "inRampPct", "inVbatCv"]) {
    assert.equal(INDEX_HTML.includes(`id="${deadId}"`), false, `dead input #${deadId} must be removed from index.html`);
  }

  const diskFiles = fs.readdirSync(JS_DIR).filter((f) => f.endsWith(".js")).sort();
  assert.deepEqual([...referencedFiles].sort(), diskFiles, "disk js/*.js must match index.html 1-to-1");
});

test("all 10 modules boot cleanly in index.html order and satisfy every cross-module CVCHG.* reference", () => {
  const refs = extractScriptRefs(INDEX_HTML);
  const { ctx, win, byId } = createMockBrowserContext();

  for (const ref of refs) {
    const file = ref.split("?")[0];
    const abs = path.join(WEBROOT, file);
    const code = fs.readFileSync(abs, "utf8");
    vm.runInContext(code, ctx, { filename: file });
  }

  const expectedMods = [
    "constants", "parsers", "state", "bridge", "ui",
    "csv", "adv", "tuning", "status", "main"
  ];
  for (const mod of expectedMods) {
    assert.ok(win.CVCHG && win.CVCHG[mod], "missing CVCHG." + mod);
  }

  // Static cross-reference check: every `CVCHG.<mod>.<prop>` and local alias (`var U = root.CVCHG.ui; U.<prop>`)
  // in js/*.js must exist on the runtime CVCHG.<mod> namespace.
  const aliasDeclRe = /var\s+([A-Z]+)\s*=\s*root\.CVCHG\.([a-z]+);/g;
  for (const ref of refs) {
    const file = ref.split("?")[0];
    const code = fs.readFileSync(path.join(WEBROOT, file), "utf8");
    const callRe = /\bCVCHG\.([a-z]+)\.([A-Za-z0-9_$]+)/g;
    let cm;
    while ((cm = callRe.exec(code)) !== null) {
      const mod = cm[1];
      const prop = cm[2];
      assert.ok(win.CVCHG[mod], `${file}: unknown module CVCHG.${mod}`);
      assert.notEqual(
        win.CVCHG[mod][prop],
        undefined,
        `${file}: missing export CVCHG.${mod}.${prop}`
      );
    }
    const aliases = {};
    let am;
    while ((am = aliasDeclRe.exec(code)) !== null) {
      aliases[am[1]] = am[2];
    }
    if (file === "js/parsers.js") aliases.C = "constants";
    for (const [alias, mod] of Object.entries(aliases)) {
      const useRe = new RegExp("\\b" + alias + "\\.([A-Za-z0-9_$]+)", "g");
      let um;
      while ((um = useRe.exec(code)) !== null) {
        const prop = um[1];
        assert.notEqual(
          win.CVCHG[mod][prop],
          undefined,
          `${file}: missing alias export ${alias}.${prop} (CVCHG.${mod}.${prop})`
        );
      }
    }
  }

  // Functional smoke: renderStatus for Qualcomm ADSP (RMX3888) and AP-VOOCPHY (PKB110)
  win.CVCHG.status.renderStatus({
    RESULT: "ok",
    MOD_VERSION: "v2.4.4-beta.2",
    DEVICE_MODEL: "RMX3888",
    CELL_SERIES: "2",
    CTL_PHASE: "adsp_assist",
    WIRED_ONLINE: "1",
    CHARGE_TYPE: "14",
    VBAT_MV: "4380",
    IBAT_MA: "-5000",
    PACK_MW: "43800",
    UI_SOC: "86",
    BATT_SOC: "85",
    BATT_TEMP: "380",
    SHELL_TEMP: "355",
    VBUS_MV: "10000",
    ADAPTER_POWER: "100000",
    DYN_CAP: "9100",
    HOOK_LOADED: "1",
    CAPS_UFCS: "1",
    CAPS_AP_VOOCPHY: "0",
    CAPS_ADSP_VOOC_ASSIST: "1",
    CAPS_VOOC_DISABLE: "1"
  });
  assert.equal(byId.get("phaseText").textContent, "ADSP 温控解限");
  assert.match(byId.get("timerResetDesc").textContent, /本机仅支持 UFCS/);
  assert.equal(win.CVCHG.tuning.isFormDirty(), false);

  // Dynamic policy engageMaxTemp < 495 must sync input max & subtitle hints, and T_FG >= 785 shows hard floor
  win.CVCHG.status.renderStatus({
    RESULT: "ok",
    MOD_VERSION: "v2.5.0",
    CTL_PHASE: "cv_only",
    POLICY_ENGAGE_MAX_TEMP: "485",
    HOOK_LOADED: "1",
    TFG_STAT: "1 786 12"
  });
  assert.equal(byId.get("phaseText").textContent, "恒压调节");
  assert.equal(byId.get("inThermalTarget").max, "48.5");
  assert.equal(byId.get("inNightThermalTarget").max, "48.5");
  assert.equal(byId.get("inEngageMaxTemp").max, "48.5");
  assert.equal(byId.get("inEngageResumeTemp").max, "48.4");
  assert.equal(byId.get("inFullHookTemp").max, "48.5");
  assert.match(byId.get("thermalTargetSub").textContent, /48\.5/);
  assert.match(byId.get("nightThermalTargetSub").textContent, /48\.5/);
  assert.match(byId.get("engageMaxTempSub").textContent, /48\.5/);
  assert.match(byId.get("fullHookTempSub").textContent, /48\.5/);
  assert.match(byId.get("guardState").children[0].children[1].textContent, /硬底线/);

  // Low-temp (<15.0°C / resume >=17.0°C) & drop-latched HoldStates must emit accurate user notices
  win.ksu = { exec() {} };
  win.CVCHG.status.renderStatus({ RESULT: "ok", MOD_VERSION: "v2.5.0", CTL_PHASE: "low_temp", HOOK_LOADED: "1" });
  assert.equal(byId.get("phaseText").textContent, "低温交还原厂");
  const ltNotices = byId.get("notices").children[0].children.map((n) => n.children[1].textContent).join(" | ");
  assert.match(ltNotices, /<15\.0°C/);
  assert.match(ltNotices, /17\.0°C/);
  win.CVCHG.status.renderStatus({ RESULT: "ok", MOD_VERSION: "v2.5.0", CTL_PHASE: "drop_latched", HOOK_LOADED: "1" });
  assert.equal(byId.get("phaseText").textContent, "掉 5V 熔断");
  delete win.ksu;

  win.CVCHG.status.renderStatus({
    RESULT: "ok",
    MOD_VERSION: "v2.4.4-beta.2",
    DEVICE_MODEL: "PKB110",
    CELL_SERIES: "1",
    CTL_PHASE: "engaged",
    WIRED_ONLINE: "1",
    CHARGE_TYPE: "14",
    HOOK_LOADED: "1",
    CAPS_UFCS: "1",
    CAPS_AP_VOOCPHY: "1",
    CAPS_ADSP_VOOC_ASSIST: "0",
    CAPS_VOOC_DISABLE: "1"
  });
  assert.match(byId.get("timerResetDesc").textContent, /本机 UFCS \/ AP-SVOOC 均支持/);

  // Functional smoke: Mode A1 card states (unsupported -> conflict -> active + dirty tracking)
  win.CVCHG.status.renderStatus({
    RESULT: "ok",
    MOD_VERSION: "v2.4.4-beta.2",
    UV_SUPPORTED: "0",
    UV_UNSUPPORTED_REASON: "no_ddrc_table",
    UV_CONFLICT: "none"
  });
  assert.equal(byId.get("uvUnlockSwitch").disabled, true);
  assert.equal(byId.get("uvNoSuperPsSwitch").disabled, true);
  assert.equal(byId.get("inUvTargetMv").disabled, true);
  assert.equal(byId.get("uvBelowThrHint").hidden, true);
  assert.equal(byId.get("uvStatusPill").textContent, "非硅碳不支持");
  assert.equal(byId.get("uvPolicyPill").textContent, "不可用");

  win.CVCHG.status.renderStatus({
    RESULT: "ok",
    MOD_VERSION: "v2.4.4-beta.2",
    UV_SUPPORTED: "1",
    UV_CONFLICT: "uvctl",
    UV_ACTIVE: "1",
    UV_MIN_MV: "2500",
    UV_MAX_MV: "3150"
  });
  assert.equal(byId.get("uvUnlockSwitch").disabled, true);
  assert.equal(byId.get("inUvTargetMv").disabled, true);
  assert.match(byId.get("uvStatusPill").textContent, /uvctl/);
  assert.match(byId.get("uvTargetSub").textContent, /uvctl/);

  win.CVCHG.status.renderStatus({
    RESULT: "ok",
    MOD_VERSION: "v2.4.4-beta.2",
    UV_SUPPORTED: "1",
    UV_CONFLICT: "none",
    UV_MIN_MV: "2500",
    UV_MAX_MV: "3150",
    UV_UV_THR_MV: "2800",
    UV_FRESH_V0_MV: "3000",
    UV_DEFAULT_TARGET_MV: "2800",
    UV_ACTIVE: "1",
    UV_EFF_SHUTDOWN_MV: "2700",
    UV_ORIG_VBAT0_MV: "3200",
    UV_ORIG_VBAT1_MV: "3250",
    UV_POLICY_APPLIED: "1",
    BATT_RM: "4120",
    BATT_REAL_FCC: "5940",
    BATT_CYCLE: "344",
    DEEP_DISCHG_COUNTS: "1758",
    CFG_UV_UNLOCK_ENABLE: "1",
    CFG_UV_TARGET_MV: "2700",
    CFG_UV_NO_SUPER_PS: "1"
  });
  assert.equal(byId.get("origDdrcVal").textContent, "3200 / 3250 mV");
  assert.equal(byId.get("battCapVal").textContent, "4120 / 5940 mAh");
  assert.equal(byId.get("battCycleVal").textContent, "344 次 / 1758");
  assert.equal(byId.get("verText"), undefined);
  assert.equal(byId.get("uvUnlockSwitch").disabled, false);
  assert.equal(byId.get("uvNoSuperPsSwitch").disabled, false);
  assert.equal(byId.get("inUvTargetMv").disabled, false);
  assert.equal(byId.get("inUvTargetMv").value, "2700");
  assert.equal(byId.get("uvBelowThrHint").hidden, false);
  assert.match(byId.get("uvBelowThrHint").textContent, /2800mV/);
  assert.equal(byId.get("uvStatusPill").textContent, "已生效 2700mV");
  assert.equal(byId.get("uvPolicyPill").textContent, "已禁用 1% 省电");
  assert.equal(win.CVCHG.tuning.isFormDirty(), false);
  byId.get("inUvTargetMv").value = "2800";
  assert.equal(win.CVCHG.tuning.isFormDirty(), true);

  // Functional smoke: CSV chart & log filter rendering
  const pts = win.CVCHG.parsers.parseCsvPoints([
    "1700000001.0,86,4400,5000,380,10000,14,9100,adsp_assist ceil=9100",
    "1700000002.0,86,4380,1400,375,5000,14,0,ADSP_RELEASE",
    "1700000012.0,100,4450,0,350,5000,4,0,stock_tail"
  ], 2, 2);
  win.CVCHG.csv.renderCsvChart(pts);
  assert.ok(byId.get("csvSvg").innerHTML.includes("<polyline"));
  win.CVCHG.state.rawLogs = "[12:00:00] ENGAGE type=15\n[12:01:00] TICK 1";
  win.CVCHG.state.logFilter = "events";
  win.CVCHG.adv.renderLogs();
  assert.equal(byId.get("logPre").textContent, "[12:00:00] ENGAGE type=15");
});
