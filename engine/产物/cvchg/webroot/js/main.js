/* cvchg WebUI 启动编排、Dock 切换与全局生命周期绑定 */
(function (root) {
  "use strict";

  var C = root.CVCHG.constants;
  var state = root.CVCHG.state;
  var U = root.CVCHG.ui;
  var CSV = root.CVCHG.csv;
  var ADV = root.CVCHG.adv;
  var TUNING = root.CVCHG.tuning;
  var STATUS = root.CVCHG.status;
  var $ = U.$;

  var curIdx = 0;

  function applyTab(i) {
    i = Math.max(0, Math.min(C.TAB_NAMES.length - 1, i));
    curIdx = i;
    var tab = C.TAB_NAMES[i];
    for (var k = 0; k < C.TAB_IDS.length; k++) {
      var panel = $(C.TAB_IDS[k]);
      if (!panel) continue;
      var on = k === i;
      if (!on) U.blurIfInside(panel);
      panel.classList.toggle("active", on);
      if (on) { panel.removeAttribute("aria-hidden"); panel.removeAttribute("inert"); }
      else { panel.setAttribute("aria-hidden", "true"); panel.setAttribute("inert", ""); }
    }
    var navs = document.querySelectorAll(".dock-item");
    for (var j = 0; j < navs.length; j++) {
      var active = Number(navs[j].getAttribute("data-tab")) === i;
      navs[j].classList.toggle("active", active);
      navs[j].setAttribute("aria-selected", active ? "true" : "false");
    }
    state.tab = tab;
    if (tab === "overview") {
      ADV.maybeSyncAdvInfo(false);
      if (!state.csvLoaded) {
        STATUS.triggerLoadDiag(true);
      }
    } else if (tab === "diag") {
      setTimeout(function () {
        if (state.tab !== "diag") return;
        if (state.csvLoaded) {
          STATUS.loadNodes();
          ADV.loadLogs();
        } else {
          STATUS.triggerLoadDiag(true);
        }
      }, 120);
    }
  }

  /* ColorOS 同款悬浮底栏：点击整条 dock 回弹 + 按住拖移切换 + 原地淡入淡出 */
  function initDockScrub() {
    var dock = $("couiDock");
    if (!dock) return;
    var activePointer = null;
    var startX = 0;
    var isDragging = false;
    var lastPointerTs = 0;

    function getMetrics(clientX) {
      var rect = dock.getBoundingClientRect();
      var pad = 5;
      var innerW = Math.max(1, rect.width - pad * 2);
      var slotW = innerW / 3;
      var relX = clientX - rect.left - pad;
      var clampedX = Math.max(0, Math.min(innerW - 1, relX));
      var targetIdx = Math.min(2, Math.floor(clampedX / slotW));
      return { targetIdx: targetIdx, rect: rect };
    }

    function updateFromClientX(clientX) {
      var m = getMetrics(clientX);
      if (m.targetIdx !== curIdx) {
        applyTab(m.targetIdx);
      }
    }

    function resetPointer() {
      activePointer = null;
      isDragging = false;
      dock.classList.remove("scrubbing");
      dock.classList.remove("is-pressed");
    }

    dock.addEventListener("pointerdown", function (e) {
      if (activePointer !== null) return;
      if (e.button !== 0 && e.pointerType === "mouse") return;
      activePointer = e.pointerId;
      startX = e.clientX;
      isDragging = false;
      dock.classList.add("is-pressed");
      try { dock.setPointerCapture(e.pointerId); } catch (_err) {}
    });

    dock.addEventListener("pointermove", function (e) {
      if (e.pointerId !== activePointer) return;
      if (!isDragging) {
        if (Math.abs(e.clientX - startX) < 6) return;
        isDragging = true;
        dock.classList.add("scrubbing");
      }
      updateFromClientX(e.clientX);
    });

    dock.addEventListener("pointerup", function (e) {
      if (e.pointerId !== activePointer) return;
      lastPointerTs = Date.now();
      if (isDragging) {
        updateFromClientX(e.clientX);
        resetPointer();
      } else {
        var m = getMetrics(e.clientX);
        var insideY = e.clientY >= m.rect.top - 16 && e.clientY <= m.rect.bottom + 16;
        resetPointer();
        if (insideY) applyTab(m.targetIdx);
      }
    });

    dock.addEventListener("pointercancel", function () {
      if (activePointer === null) return;
      resetPointer();
    });
    dock.addEventListener("lostpointercapture", function () {
      if (activePointer === null) return;
      resetPointer();
    });

    var items = document.querySelectorAll(".dock-item");
    for (var i = 0; i < items.length; i++) {
      items[i].addEventListener("click", function () {
        if (Date.now() - lastPointerTs < 350) return;
        applyTab(Number(this.getAttribute("data-tab")));
      });
    }
  }

  function bindGlobalEvents() {
    // 按 z-index 从顶到底注册全部底部弹层
    U.setSheetLayers([
      { mask: "modalBackdrop",      sheet: "modalSheet",      close: U.closeModal },
      { mask: "timePickerBackdrop", sheet: "timePickerSheet", close: TUNING.closeTimePicker },
      { mask: "csvSheet",           sheet: "csvSheetPanel",   close: CSV.closeCsvSheet },
      { mask: "advBackdrop",        sheet: "advSheet",        close: ADV.closeAdvSheet },
      { mask: "reconBackdrop",      sheet: "reconSheet",      close: ADV.closeReconSheet },
      { mask: "logBackdrop",        sheet: "logSheet",        close: ADV.closeLogSheet },
      { mask: "csvModalBackdrop",   sheet: "csvModalSheet",   close: CSV.closeCsvModal }
    ]);

    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape") {
        var layers = U.getSheetLayers();
        for (var i = 0; i < layers.length; i++) {
          if (U.isMaskOpen(layers[i].mask)) {
            layers[i].close();
            return;
          }
        }
      }
    });

    U.onEl("modalCancel", "click", U.closeModal);
    U.onEl("modalBackdrop", "click", function (e) {
      if (e.target === $("modalBackdrop")) U.closeModal();
    });
    U.onEl("modalConfirm", "click", U.confirmModal);

    U.bindSheetDragDismiss("modalDragZone", "modalSheet", "modalBackdrop", U.closeModal);
    U.bindSheetDragDismiss("timePickerDragZone", "timePickerSheet", "timePickerBackdrop", TUNING.closeTimePicker);
    U.bindSheetDragDismiss("csvSheetDragZone", "csvSheetPanel", "csvSheet", CSV.closeCsvSheet);
    U.bindSheetDragDismiss("advDragZone", "advSheet", "advBackdrop", ADV.closeAdvSheet);
    U.bindSheetDragDismiss("csvModalDragZone", "csvModalSheet", "csvModalBackdrop", CSV.closeCsvModal);
    U.bindSheetDragDismiss("reconDragZone", "reconSheet", "reconBackdrop", ADV.closeReconSheet);
    U.bindSheetDragDismiss("logDragZone", "logSheet", "logBackdrop", ADV.closeLogSheet);
  }

  document.addEventListener("pointerdown", function once() {
    document.removeEventListener("pointerdown", once);
    U.tryFullscreen();
  }, { passive: true });

  U.initTheme();
  initDockScrub();
  bindGlobalEvents();
  STATUS.bindOpsEvents();
  TUNING.bindTuningEvents();
  CSV.bindCsvEvents();
  ADV.bindAdvAndDiagSheetEvents();
  STATUS.loadStatus(true).catch(function () {});

  document.addEventListener("visibilitychange", function () {
    if (!document.hidden && !state.busy && !state.csvScrubbing) {
      STATUS.loadStatus(false);
      if (state.tab === "overview" || U.isMaskOpen("advBackdrop")) ADV.maybeSyncAdvInfo(false);
      if ((state.tab === "overview" || state.tab === "diag") && !U.isMaskOpen("csvModalBackdrop")) {
        STATUS.triggerLoadDiag(true, true);
      }
    }
  });
  setInterval(function () {
    if (!document.hidden) STATUS.loadStatus(false);
  }, C.POLL_MS);

  root.CVCHG.main = {
    applyTab: applyTab,
    initDockScrub: initDockScrub
  };
})(window);
