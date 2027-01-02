/* cvchg WebUI 公共 DOM 原语、弹层管理、确认弹窗与主题切换 */
(function (root) {
  "use strict";

  var state = root.CVCHG.state;

  var toastTimer = null;
  var modalCallback = null;
  var sheetLayers = [];

  function $(id) { return document.getElementById(id); }

  function setText(id, text) {
    var el = $(id);
    if (el) el.textContent = text;
  }

  // 安全的 addEventListener：元素缺失只告警不抛错，避免单点缺失阻断后续事件绑定
  function onEl(id, ev, fn, opts) {
    var el = typeof id === "string" ? $(id) : id;
    if (!el) { console.warn("[bind] 缺少元素 #" + id + " ,已跳过 " + ev); return null; }
    el.addEventListener(ev, fn, opts);
    return el;
  }

  function blurIfInside(container) {
    try {
      var ae = document.activeElement;
      if (ae && container && container.contains(ae) && typeof ae.blur === "function") {
        ae.blur();
      }
    } catch (_e) {}
  }

  function setBusy(on) {
    state.busy = !!on;
    var bar = $("busyBar");
    if (bar) bar.hidden = !on;
    if (root.CVCHG.tuning && root.CVCHG.tuning.updateSavePill) {
      root.CVCHG.tuning.updateSavePill();
    }
  }

  function toast(msg) {
    var el = $("toast");
    if (!el) return;
    el.textContent = msg;
    el.hidden = false;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(function () { el.hidden = true; }, 2800);
  }

  function setSheetLayers(layers) {
    sheetLayers = Array.isArray(layers) ? layers : [];
  }

  function getSheetLayers() {
    return sheetLayers;
  }

  function isMaskOpen(id) {
    var el = $(id);
    return !!(el && el.classList.contains("open"));
  }

  function syncScrollLock() {
    var anyOpen = false;
    for (var i = 0; i < sheetLayers.length; i++) {
      if (isMaskOpen(sheetLayers[i].mask)) { anyOpen = true; break; }
    }
    document.documentElement.classList.toggle("modal-open", anyOpen);
    document.body.classList.toggle("modal-open", anyOpen);
  }

  function openSheetMask(maskId, sheetId) {
    var mask = $(maskId);
    var sheet = $(sheetId);
    if (!mask || !sheet) return;
    sheet.style.transform = "";
    sheet.classList.remove("dragging");
    mask.setAttribute("aria-hidden", "false");
    // 解除 content-visibility: hidden 后强制同步结算初始布局，确保首次弹窗有 translateY(100%) 过渡起点
    void sheet.offsetHeight;
    requestAnimationFrame(function () {
      if (mask.getAttribute("aria-hidden") !== "false") return;
      mask.classList.add("open");
      syncScrollLock();
    });
    syncScrollLock();
  }

  function closeSheetMask(maskId, sheetId) {
    var mask = $(maskId);
    var sheet = $(sheetId);
    if (!mask) return;
    blurIfInside(mask);
    if (sheet) {
      sheet.classList.remove("dragging");
      sheet.style.transform = "";
    }
    mask.classList.remove("open");
    mask.setAttribute("aria-hidden", "true");
    syncScrollLock();
  }

  function bindSheetDragDismiss(zoneId, sheetId, maskId, onClose) {
    var zone = $(zoneId);
    var sheet = $(sheetId);
    var mask = $(maskId);
    if (!zone || !sheet || !mask) return;
    var pid = null;
    var startY = 0;
    var dy = 0;
    zone.addEventListener("pointerdown", function (e) {
      if (pid !== null || !mask.classList.contains("open")) return;
      pid = e.pointerId;
      startY = e.clientY;
      dy = 0;
      sheet.classList.add("dragging");
      try { zone.setPointerCapture(e.pointerId); } catch (_err) {}
    });
    zone.addEventListener("pointermove", function (e) {
      if (e.pointerId !== pid) return;
      dy = Math.max(0, e.clientY - startY);
      sheet.style.transform = "translate3d(0, " + dy.toFixed(1) + "px, 0)";
    });
    function finishDrag() {
      if (pid === null) return;
      pid = null;
      sheet.classList.remove("dragging");
      if (dy > 72) {
        onClose();
      } else {
        sheet.style.transform = "";
      }
      dy = 0;
    }
    zone.addEventListener("pointerup", function (e) {
      if (e.pointerId !== pid) return;
      finishDrag();
    });
    zone.addEventListener("pointercancel", finishDrag);
    zone.addEventListener("lostpointercapture", finishDrag);
  }

  // touchmove guard：任一弹层打开时，起点落在弹层内容区外的拖动直接拦截，防止穿透滚动底层面板
  document.addEventListener("touchmove", function (e) {
    var anyOpen = false;
    var inside = false;
    var t = e.target;
    for (var i = 0; i < sheetLayers.length; i++) {
      if (!isMaskOpen(sheetLayers[i].mask)) continue;
      anyOpen = true;
      var sheetEl = $(sheetLayers[i].sheet);
      if (sheetEl && sheetEl.contains(t)) { inside = true; break; }
    }
    if (anyOpen && !inside && e.cancelable) e.preventDefault();
  }, { passive: false });

  function openModal(title, body, onConfirm, isDanger) {
    $("modalTitle").textContent = title;
    $("modalBody").textContent = body;
    var confirmBtn = $("modalConfirm");
    if (confirmBtn) confirmBtn.className = isDanger ? "coui-danger-btn" : "coui-primary-btn";
    modalCallback = onConfirm || null;
    openSheetMask("modalBackdrop", "modalSheet");
  }

  function closeModal() {
    modalCallback = null;
    closeSheetMask("modalBackdrop", "modalSheet");
  }

  function confirmModal() {
    var cb = modalCallback;
    closeModal();
    if (cb) {
      try { cb(); } catch (e) { console.error(e); }
    }
  }

  function isSwitchOn(id) {
    var el = $(id);
    return !!(el && el.classList.contains("on"));
  }

  function setSwitch(id, on) {
    var el = $(id);
    if (!el) return;
    el.classList.toggle("on", !!on);
    el.setAttribute("aria-checked", on ? "true" : "false");
  }

  function createNoticeEl(kind, text) {
    var box = document.createElement("div");
    box.className = "notice " + kind;
    var ico = document.createElement("div");
    ico.className = "notice-ico";
    var sp = document.createElement("span");
    sp.textContent = kind === "ok" ? "✓" : (kind === "danger" ? "!" : "i");
    ico.appendChild(sp);
    var msg = document.createElement("div");
    msg.textContent = text;
    box.appendChild(ico);
    box.appendChild(msg);
    return box;
  }

  function renderKvTwoLine(el, mainText, subText) {
    if (!el) return;
    var mainStr = mainText || "—";
    var subStr = subText || "";
    var sig = mainStr + "\0" + subStr;
    if (el._kvSig === sig) return;
    el._kvSig = sig;
    var frag = document.createDocumentFragment();
    frag.appendChild(document.createTextNode(mainStr));
    if (subStr) {
      var sub = document.createElement("small");
      sub.className = "kv-sub";
      sub.textContent = subStr;
      frag.appendChild(sub);
    }
    el.replaceChildren(frag);
  }

  function createKvCell(label, valueText, subText) {
    var cell = document.createElement("div");
    cell.className = "kv-cell";
    var sp = document.createElement("span");
    sp.textContent = label;
    var b = document.createElement("b");
    b.textContent = valueText;
    cell.appendChild(sp);
    cell.appendChild(b);
    if (subText) {
      var sm = document.createElement("small");
      sm.textContent = subText;
      cell.appendChild(sm);
    }
    return cell;
  }

  function tryFullscreen() {
    try {
      if (document.fullscreenElement) return;
      var el = document.documentElement;
      if (!el.requestFullscreen) return;
      var pr = el.requestFullscreen({ navigationUI: "hide" });
      if (pr && pr.catch) pr.catch(function () {});
    } catch (e) {}
  }

  function initTheme() {
    var htmlRoot = document.documentElement;
    var mq = root.matchMedia ? root.matchMedia("(prefers-color-scheme: dark)") : null;
    try {
      var saved = root.localStorage && root.localStorage.getItem("cvchg_theme");
      if (saved === "light" || saved === "dark") {
        htmlRoot.setAttribute("data-theme", saved);
      }
    } catch (e) {}

    function isCurrentlyDark() {
      var attr = htmlRoot.getAttribute("data-theme");
      if (attr === "dark") return true;
      if (attr === "light") return false;
      return !!(mq && mq.matches);
    }

    // 点一次直接按当前视觉明暗反转，并临时禁用过渡保证所有按钮与卡片同帧换色
    onEl("themeBtn", "click", function () {
      var next = isCurrentlyDark() ? "light" : "dark";
      htmlRoot.classList.add("theme-switching");
      htmlRoot.setAttribute("data-theme", next);
      void htmlRoot.offsetHeight;
      requestAnimationFrame(function () {
        requestAnimationFrame(function () {
          htmlRoot.classList.remove("theme-switching");
        });
      });
      try { root.localStorage && root.localStorage.setItem("cvchg_theme", next); } catch (e) {}
    });
  }

  root.CVCHG.ui = {
    $: $,
    setText: setText,
    onEl: onEl,
    blurIfInside: blurIfInside,
    setBusy: setBusy,
    toast: toast,
    setSheetLayers: setSheetLayers,
    getSheetLayers: getSheetLayers,
    isMaskOpen: isMaskOpen,
    syncScrollLock: syncScrollLock,
    openSheetMask: openSheetMask,
    closeSheetMask: closeSheetMask,
    bindSheetDragDismiss: bindSheetDragDismiss,
    openModal: openModal,
    closeModal: closeModal,
    confirmModal: confirmModal,
    isSwitchOn: isSwitchOn,
    setSwitch: setSwitch,
    createNoticeEl: createNoticeEl,
    renderKvTwoLine: renderKvTwoLine,
    createKvCell: createKvCell,
    tryFullscreen: tryFullscreen,
    initTheme: initTheme
  };
})(window);
