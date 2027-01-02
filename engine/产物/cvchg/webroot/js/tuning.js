/* cvchg WebUI 参数调优表单、脏状态管理、增量提交与 24 小时制 3D 滚轮时间选择器 */
(function (root) {
  "use strict";

  var C = root.CVCHG.constants;
  var P = root.CVCHG.parsers;
  var state = root.CVCHG.state;
  var B = root.CVCHG.bridge;
  var U = root.CVCHG.ui;
  var $ = U.$;

  var pps55wAutoBumpedFrom = null;

  // ---- ColorOS 17 / iOS 风格 24 小时制无限循环 3D 滚轮时间选择器（零依赖）----
  var tpTargetId = "";
  var tpHour = 23;
  var tpMin = 0;
  var tpBuilt = false;
  var tpScrollRaf = 0;
  var tpRecenterTimers = { h: 0, m: 0 };
  var tpTouching = { h: false, m: false };
  var tpTargetVal = { h: null, m: null };
  var tpLastRange = { h: [0, -1], m: [0, -1] };

  function buildTimePickerCols() {
    if (tpBuilt) return;
    var hCol = $("timePickerHourCol");
    var mCol = $("timePickerMinCol");
    if (!hCol || !mCol) return;
    var fill = function (col, count, kind) {
      var frag = document.createDocumentFragment();
      var total = count * C.TP_CYCLES;
      for (var i = 0; i < total; i++) {
        var v = i % count;
        var item = document.createElement("div");
        item.className = "tp-item";
        item.setAttribute("role", "option");
        item.setAttribute("data-kind", kind);
        item.setAttribute("data-idx", String(i));
        item.setAttribute("data-val", String(v));
        item.textContent = P.pad2(v);
        frag.appendChild(item);
      }
      col.replaceChildren(frag);
    };
    fill(hCol, 24, "h");
    fill(mCol, 60, "m");
    tpBuilt = true;
  }

  function applyTpWheel3d(colId, kind) {
    var col = $(colId);
    if (!col) return 0;
    var items = col.children;
    if (!items.length) return 0;
    var exact = col.scrollTop / C.TP_ITEM_H;
    var center = Math.max(0, Math.min(items.length - 1, Math.round(exact)));
    var minI = Math.max(0, Math.floor(exact) - 4);
    var maxI = Math.min(items.length - 1, Math.ceil(exact) + 4);
    var prev = tpLastRange[kind];
    for (var p = prev[0]; p <= prev[1]; p++) {
      if (p < minI || p > maxI) {
        var oldEl = items[p];
        if (oldEl) {
          oldEl.style.transform = "";
          oldEl.style.opacity = "";
          oldEl.classList.remove("active");
          oldEl.setAttribute("aria-selected", "false");
        }
      }
    }
    for (var i = minI; i <= maxI; i++) {
      var el = items[i];
      var dist = i - exact;
      var abs = Math.min(3, Math.abs(dist));
      var rot = Math.max(-68, Math.min(68, -dist * 25));
      var sc = 1 - abs * 0.11;
      var op = abs < 0.45 ? 1 : Math.max(0.08, 0.58 - (abs - 1) * 0.34);
      el.style.transform = "perspective(260px) rotateX(" + rot.toFixed(1) + "deg) scale(" + sc.toFixed(3) + ")";
      el.style.opacity = op.toFixed(2);
      var on = i === center;
      el.classList.toggle("active", on);
      el.setAttribute("aria-selected", on ? "true" : "false");
    }
    tpLastRange[kind] = [minI, maxI];
    return center;
  }

  function updateTimePickerUI() {
    var curStr = P.pad2(tpHour) + ":" + P.pad2(tpMin);
    var previewEl = $("timePickerPreview");
    if (previewEl) {
      var sStr = tpTargetId === "inNightStart" ? curStr : (($("inNightStart") && $("inNightStart").value) || "23:00");
      var eStr = tpTargetId === "inNightEnd" ? curStr : (($("inNightEnd") && $("inNightEnd").value) || "07:00");
      var sp = P.parseHhmmPair(sStr, 23, 0);
      var ep = P.parseHhmmPair(eStr, 7, 0);
      var sm = sp[0] * 60 + sp[1];
      var em = ep[0] * 60 + ep[1];
      if (sm === em) {
        previewEl.classList.add("warn");
        previewEl.textContent = sStr + " – " + eStr + " · 起止时间不能相同";
      } else {
        previewEl.classList.remove("warn");
        var diff = (em - sm + 1440) % 1440;
        var dh = Math.floor(diff / 60);
        var dm = diff % 60;
        var dur = (dh > 0 ? dh + " 小时" : "") + (dh > 0 && dm > 0 ? " " : "") + (dm > 0 ? dm + " 分钟" : "");
        previewEl.textContent = "夜间时段 " + sStr + " – " + eStr + "（" + (sm > em ? "跨午夜 · " : "") + "共 " + dur + "）";
      }
    }
    var pWrap = $("timePickerPresets");
    if (pWrap) {
      var btns = pWrap.querySelectorAll(".chip-btn");
      for (var j = 0; j < btns.length; j++) {
        btns[j].classList.toggle("active", btns[j].getAttribute("data-time") === curStr);
      }
    }
  }

  function recenterTpColIfNeeded(colId, count, kind) {
    if (tpTouching[kind]) return;
    var col = $(colId);
    if (!col) return;
    var idx = Math.round(col.scrollTop / C.TP_ITEM_H);
    if (idx < count * 2 || idx >= count * (C.TP_CYCLES - 2)) {
      var val = ((idx % count) + count) % count;
      var targetIdx = C.TP_MID_CYCLE * count + val;
      col.scrollTop = targetIdx * C.TP_ITEM_H;
      applyTpWheel3d(colId, kind);
    }
  }

  function scheduleTpRecenter(colId, count, kind) {
    if (tpRecenterTimers[kind]) clearTimeout(tpRecenterTimers[kind]);
    tpRecenterTimers[kind] = setTimeout(function () {
      tpRecenterTimers[kind] = 0;
      if (tpTouching[kind]) return;
      tpTargetVal[kind] = null;
      recenterTpColIfNeeded(colId, count, kind);
      syncTimePickerFromScroll();
    }, 150);
  }

  function scrollTimePickerTo(h, m, smooth) {
    var targetH = Math.max(0, Math.min(23, h));
    var targetM = Math.max(0, Math.min(59, m));
    tpHour = targetH;
    tpMin = targetM;
    tpTargetVal.h = smooth ? targetH : null;
    tpTargetVal.m = smooth ? targetM : null;
    var moveCol = function (colId, count, targetVal, kind) {
      var col = $(colId);
      if (!col) return;
      var destIdx;
      if (smooth) {
        var curIdx = Math.round(col.scrollTop / C.TP_ITEM_H);
        var curVal = ((curIdx % count) + count) % count;
        var delta = targetVal - curVal;
        if (delta > count / 2) delta -= count;
        if (delta < -count / 2) delta += count;
        destIdx = curIdx + delta;
        if (destIdx < count || destIdx >= count * (C.TP_CYCLES - 1)) {
          destIdx = C.TP_MID_CYCLE * count + targetVal;
        }
        if (col.scrollTo) col.scrollTo({ top: destIdx * C.TP_ITEM_H, behavior: "smooth" });
        else col.scrollTop = destIdx * C.TP_ITEM_H;
        scheduleTpRecenter(colId, count, kind);
      } else {
        destIdx = C.TP_MID_CYCLE * count + targetVal;
        col.scrollTop = destIdx * C.TP_ITEM_H;
      }
      applyTpWheel3d(colId, kind);
    };
    moveCol("timePickerHourCol", 24, targetH, "h");
    moveCol("timePickerMinCol", 60, targetM, "m");
    updateTimePickerUI();
  }

  function syncTimePickerFromScroll() {
    var hIdx = applyTpWheel3d("timePickerHourCol", "h");
    var mIdx = applyTpWheel3d("timePickerMinCol", "m");
    if (tpTargetVal.h === null) tpHour = ((hIdx % 24) + 24) % 24;
    if (tpTargetVal.m === null) tpMin = ((mIdx % 60) + 60) % 60;
    updateTimePickerUI();
  }

  function openTimePicker(inputId, title) {
    var el = $(inputId);
    if (!el || el.disabled) return;
    buildTimePickerCols();
    tpTargetId = inputId;
    U.setText("timePickerTitle", title || "选择时间");
    var fbH = inputId === "inNightEnd" ? 7 : 23;
    var pair = P.parseHhmmPair(el.value, fbH, 0);

    var pWrap = $("timePickerPresets");
    if (pWrap) {
      var list = C.TP_PRESETS[inputId] || ["22:00", "23:00", "07:00", "08:00"];
      var pFrag = document.createDocumentFragment();
      for (var i = 0; i < list.length; i++) {
        var btn = document.createElement("button");
        btn.type = "button";
        btn.className = "chip-btn";
        btn.setAttribute("data-time", list[i]);
        btn.textContent = list[i];
        pFrag.appendChild(btn);
      }
      pWrap.replaceChildren(pFrag);
    }

    U.openSheetMask("timePickerBackdrop", "timePickerSheet");
    scrollTimePickerTo(pair[0], pair[1], false);
    requestAnimationFrame(function () {
      scrollTimePickerTo(pair[0], pair[1], false);
    });
  }

  function closeTimePicker() {
    if (tpScrollRaf) { cancelAnimationFrame(tpScrollRaf); tpScrollRaf = 0; }
    if (tpRecenterTimers.h) { clearTimeout(tpRecenterTimers.h); tpRecenterTimers.h = 0; }
    if (tpRecenterTimers.m) { clearTimeout(tpRecenterTimers.m); tpRecenterTimers.m = 0; }
    tpTouching.h = false;
    tpTouching.m = false;
    tpTargetVal.h = null;
    tpTargetVal.m = null;
    U.closeSheetMask("timePickerBackdrop", "timePickerSheet");
    tpTargetId = "";
  }

  function confirmTimePicker() {
    var el = tpTargetId ? $(tpTargetId) : null;
    if (!el) {
      closeTimePicker();
      return;
    }
    var val = P.pad2(tpHour) + ":" + P.pad2(tpMin);
    el.value = val;
    setDirty(isFormDirty());
    var otherId = tpTargetId === "inNightStart" ? "inNightEnd" : (tpTargetId === "inNightEnd" ? "inNightStart" : "");
    closeTimePicker();
    if (otherId && $(otherId) && $(otherId).value === val) {
      U.toast("起止时间目前相同，应用前请记得调整");
    }
  }

  // ---- 表单字段同步、脏检查与增量提交 ----

  function syncPolicyConstraints(d) {
    var pol = P.getPolicy(d || state.status);
    var warmC = (pol.warmTarget / 10).toFixed(1);
    var overC = (pol.overHigh / 10).toFixed(1);
    var maxTempC = (pol.engageMaxTemp / 10).toFixed(1);
    var maxResumeC = (Math.max(300, pol.engageMaxTemp - 1) / 10).toFixed(1);

    if ($("inThermalTarget")) $("inThermalTarget").max = maxTempC;
    if ($("inNightThermalTarget")) $("inNightThermalTarget").max = maxTempC;
    if ($("inEngageMaxTemp")) $("inEngageMaxTemp").max = maxTempC;
    if ($("inEngageResumeTemp")) $("inEngageResumeTemp").max = maxResumeC;
    if ($("inFullHookTemp")) $("inFullHookTemp").max = maxTempC;
    U.setText("thermalTargetSub", "30 – " + maxTempC + " °C · 充电时尽量维持在此温度附近");
    U.setText("nightThermalTargetSub", "30 – " + maxTempC + " °C · 夜间充电维持的目标温度");
    U.setText("engageMaxTempSub", "35 – " + maxTempC + " °C · 达到即交还原厂");
    U.setText("engageResumeTempSub", "30 – " + maxResumeC + " °C · 须低于退回阈值");
    U.setText("fullHookTempSub", "30 – " + maxTempC + " °C · 超温自动关闭满充拦截");

    if ($("inPpsCapMax")) $("inPpsCapMax").max = "6000";
    U.setText("ufcsCapMaxSub", "500 – 13700 mA");
    U.setText("ppsCapMaxSub", "500 – 6000 mA");
    U.setText("svoocCapMaxSub", "500 – 12700 mA（100mA 步进）");
    U.setText("warmDesc", "覆盖 UFCS / PPS / SVOOC，接管期自动抬升至 " + warmC + "°C，保留原厂 " + overC + "°C 高温保护");
    U.setText("hvBaselineDesc", "默认按机型基线锁定，解锁后可修改");

    var uv = P.getUvInfo(d || state.status);
    var uvInput = $("inUvTargetMv");
    if (uvInput) {
      if (uv.supported && uv.minMv > 0 && uv.maxMv > 0) {
        uvInput.min = String(uv.minMv);
        uvInput.max = String(uv.maxMv);
      } else {
        uvInput.min = "2450";
        uvInput.max = "3300";
      }
      uvInput.disabled = !uv.supported;
    }
    syncUvBelowThrHint(uv);
  }

  function syncUvBelowThrHint(uv) {
    var hint = $("uvBelowThrHint");
    if (!hint) return;
    if (!uv || !uv.supported || uv.uvThr <= 0 || !$("inUvTargetMv")) {
      hint.hidden = true;
      return;
    }
    var cur = Math.round(P.num($("inUvTargetMv").value, uv.displayTarget));
    var show = cur > 0 && cur < uv.uvThr;
    hint.hidden = !show;
    if (show) {
      hint.textContent = "低于本机建议下限 " + uv.uvThr + "mV，低温或电池老化时可能提前关机";
    }
  }

  function syncFsRecoverMax(warnMv) {
    var fsEl = $("inFsRecover");
    if (!fsEl) return;
    var w = P.num(warnMv, 4500);
    if (w < 4200 || w > 4580) w = 4500;
    fsEl.max = String(w);
  }

  function getSelectedCellSeries() {
    var grp = $("cellSeriesGroup");
    if (!grp) return 0;
    var active = grp.querySelector(".chip-btn.active");
    if (!active) return 0;
    var v = P.num(active.getAttribute("data-cell-series"), 0);
    return (v === 1 || v === 2) ? v : 0;
  }

  function setSelectedCellSeries(val) {
    var v = (val === 1 || val === 2) ? val : 0;
    var grp = $("cellSeriesGroup");
    if (!grp) return;
    var btns = grp.querySelectorAll(".chip-btn");
    for (var i = 0; i < btns.length; i++) {
      var on = P.num(btns[i].getAttribute("data-cell-series"), 0) === v;
      btns[i].classList.toggle("active", on);
      btns[i].setAttribute("aria-checked", on ? "true" : "false");
    }
  }

  function readNumInput(id, label, scale) {
    var el = $(id);
    if (!el) return null;
    var raw = String(el.value || "").trim();
    if (!raw) {
      U.toast("请填写有效数值: " + label);
      return null;
    }
    var n = Number(raw);
    if (!isFinite(n)) {
      U.toast("数值格式无效: " + label);
      return null;
    }
    var mn = el.min !== "" ? Number(el.min) : NaN;
    var mx = el.max !== "" ? Number(el.max) : NaN;
    if (isFinite(mn) && n < mn) { U.toast(label + " 不能小于 " + el.min); try { el.focus(); } catch (e) {} return null; }
    if (isFinite(mx) && n > mx) { U.toast(label + " 不能大于 " + el.max); try { el.focus(); } catch (e) {} return null; }
    var val = Math.round(n * (scale || 1));
    if (!isFinite(val) || val < 0 || val > 1e9) {
      U.toast("数值超出允许范围: " + label);
      return null;
    }
    return val;
  }

  function parseHhmmInput(inputId, label) {
    var el = $(inputId);
    if (!el) return null;
    var s = String(el.value || "").trim();
    var m = /^(\d{1,2}):(\d{2})$/.exec(s);
    if (!m) { U.toast(label + "格式无效"); return null; }
    var hh = Number(m[1]), mm = Number(m[2]);
    if (hh < 0 || hh > 23 || mm < 0 || mm > 59) { U.toast(label + "超出范围"); return null; }
    return hh * 100 + mm;
  }

  function fillTuningForm(d) {
    var baseline = {};
    for (var i = 0; i < C.FORM_FIELDS.length; i++) {
      var f = C.FORM_FIELDS[i];
      var confKey = f[0], inputId = f[1], scale = f[3], defVal = f[4];
      var intVal = Math.round(P.num(d["CFG_" + confKey], defVal));
      baseline[confKey] = intVal;
      var el = $(inputId);
      if (el) el.value = P.formatFieldValue(intVal, scale);
    }
    for (var s = 0; s < C.SWITCH_FIELDS.length; s++) {
      var sf = C.SWITCH_FIELDS[s];
      var sKey = sf[0], swId = sf[1], sDef = sf[2];
      var sVal = (d["CFG_" + sKey] !== undefined && d["CFG_" + sKey] !== "")
        ? (P.num(d["CFG_" + sKey], sDef) === 1 ? 1 : 0)
        : sDef;
      baseline[sKey] = sVal;
      U.setSwitch(swId, sVal === 1);
    }
    var csVal = P.num(d.CFG_CELL_SERIES, 0);
    if (csVal !== 1 && csVal !== 2) csVal = 0;
    baseline.CELL_SERIES = csVal;
    setSelectedCellSeries(csVal);
    var ns = Math.round(P.num(d.CFG_NIGHT_THERMAL_START, 2300));
    var ne = Math.round(P.num(d.CFG_NIGHT_THERMAL_END, 700));
    baseline.NIGHT_THERMAL_START = ns;
    baseline.NIGHT_THERMAL_END = ne;
    if ($("inNightStart")) $("inNightStart").value = P.formatHhmm(ns, 2300);
    if ($("inNightEnd")) $("inNightEnd").value = P.formatHhmm(ne, 700);
    var uv = P.getUvInfo(d);
    baseline.UV_TARGET_MV = uv.cfgTarget;
    baseline._UV_DISPLAY_MV = uv.supported && uv.displayTarget > 0 ? uv.displayTarget : 0;
    if ($("inUvTargetMv")) {
      $("inUvTargetMv").value = baseline._UV_DISPLAY_MV > 0 ? String(baseline._UV_DISPLAY_MV) : "";
    }
    state.formBaseline = baseline;
    pps55wAutoBumpedFrom = null;
    syncFsRecoverMax(baseline.WARN_ZONE);
    syncUvBelowThrHint(uv);
    setDirty(false);
  }

  function restoreAllFieldsFromBaseline() {
    var base = state.formBaseline;
    if (!base) return;
    pps55wAutoBumpedFrom = null;
    for (var i = 0; i < C.FORM_FIELDS.length; i++) {
      var f = C.FORM_FIELDS[i];
      var el = $(f[1]);
      if (el && base[f[0]] !== undefined) {
        el.value = P.formatFieldValue(base[f[0]], f[3]);
      }
    }
    for (var s = 0; s < C.SWITCH_FIELDS.length; s++) {
      var sf = C.SWITCH_FIELDS[s];
      if (base[sf[0]] !== undefined) {
        U.setSwitch(sf[1], base[sf[0]] === 1);
      }
    }
    if (base.CELL_SERIES !== undefined) {
      setSelectedCellSeries(base.CELL_SERIES);
    }
    if (base.NIGHT_THERMAL_START !== undefined && $("inNightStart")) {
      $("inNightStart").value = P.formatHhmm(base.NIGHT_THERMAL_START, 2300);
    }
    if (base.NIGHT_THERMAL_END !== undefined && $("inNightEnd")) {
      $("inNightEnd").value = P.formatHhmm(base.NIGHT_THERMAL_END, 700);
    }
    if (base._UV_DISPLAY_MV !== undefined && $("inUvTargetMv")) {
      $("inUvTargetMv").value = base._UV_DISPLAY_MV > 0 ? String(base._UV_DISPLAY_MV) : "";
    }
    var uv = P.getUvInfo(state.status);
    syncUvBelowThrHint(uv);
    syncFsRecoverMax(base.WARN_ZONE);
    updateCollapsibleBadges();
  }

  function syncBaselineFromPairs(pairs) {
    if (!pairs || !pairs.length) return;
    var kvMap = {};
    for (var i = 0; i < pairs.length; i++) {
      var eq = pairs[i].indexOf("=");
      if (eq > 0) kvMap[pairs[i].slice(0, eq)] = pairs[i].slice(eq + 1);
    }
    if (state.status) {
      for (var k in kvMap) {
        if (kvMap.hasOwnProperty(k)) state.status["CFG_" + k] = kvMap[k];
      }
    }
    if (!state.formBaseline) return;
    for (var j = 0; j < C.FORM_FIELDS.length; j++) {
      var f = C.FORM_FIELDS[j];
      var confKey = f[0];
      if (kvMap.hasOwnProperty(confKey)) {
        state.formBaseline[confKey] = Math.round(P.num(kvMap[confKey], f[4]));
      }
    }
    for (var s = 0; s < C.SWITCH_FIELDS.length; s++) {
      var sf = C.SWITCH_FIELDS[s];
      if (kvMap.hasOwnProperty(sf[0])) {
        state.formBaseline[sf[0]] = P.num(kvMap[sf[0]], sf[2]) === 1 ? 1 : 0;
      }
    }
    if (kvMap.hasOwnProperty("CELL_SERIES")) {
      var cs = P.num(kvMap.CELL_SERIES, 0);
      state.formBaseline.CELL_SERIES = (cs === 1 || cs === 2) ? cs : 0;
    }
    if (kvMap.hasOwnProperty("NIGHT_THERMAL_START")) {
      state.formBaseline.NIGHT_THERMAL_START = Math.round(P.num(kvMap.NIGHT_THERMAL_START, 2300));
    }
    if (kvMap.hasOwnProperty("NIGHT_THERMAL_END")) {
      state.formBaseline.NIGHT_THERMAL_END = Math.round(P.num(kvMap.NIGHT_THERMAL_END, 700));
    }
    if (kvMap.hasOwnProperty("UV_TARGET_MV")) {
      var uvt = Math.round(P.num(kvMap.UV_TARGET_MV, 0));
      state.formBaseline.UV_TARGET_MV = uvt;
      if (uvt > 0) state.formBaseline._UV_DISPLAY_MV = uvt;
    }
    if (kvMap.hasOwnProperty("WARN_ZONE")) {
      syncFsRecoverMax(state.formBaseline.WARN_ZONE);
    }
    if (state.status) {
      state.lastTuningCfgKey = P.tuningCfgSig(state.status);
    }
    pps55wAutoBumpedFrom = null;
  }

  function restoreHvFieldsFromBaseline() {
    var base = state.formBaseline;
    if (!base) return;
    for (var i = 0; i < C.FORM_FIELDS.length; i++) {
      var f = C.FORM_FIELDS[i];
      if (!f[5]) continue;
      var el = $(f[1]);
      if (el && base[f[0]] !== undefined) {
        el.value = P.formatFieldValue(base[f[0]], f[3]);
      }
    }
    syncFsRecoverMax(base.WARN_ZONE);
    updateCollapsibleBadges();
  }

  function isFormDirty() {
    var base = state.formBaseline;
    if (!base) return false;
    for (var i = 0; i < C.FORM_FIELDS.length; i++) {
      var f = C.FORM_FIELDS[i];
      if (f[5] && !state.hvUnlocked) continue;
      var el = $(f[1]);
      if (!el) continue;
      var raw = String(el.value || "").trim();
      if (!raw) return true;
      var n = Number(raw);
      if (!isFinite(n)) return true;
      var curInt = Math.round(n * f[3]);
      if (curInt !== base[f[0]]) return true;
    }
    for (var s = 0; s < C.SWITCH_FIELDS.length; s++) {
      var sf = C.SWITCH_FIELDS[s];
      if (base[sf[0]] === undefined) continue;
      var curSw = U.isSwitchOn(sf[1]) ? 1 : 0;
      if (curSw !== base[sf[0]]) return true;
    }
    if (base.CELL_SERIES !== undefined && getSelectedCellSeries() !== base.CELL_SERIES) {
      return true;
    }
    if (base.NIGHT_THERMAL_START !== undefined && $("inNightStart")) {
      if ($("inNightStart").value !== P.formatHhmm(base.NIGHT_THERMAL_START, 2300)) return true;
    }
    if (base.NIGHT_THERMAL_END !== undefined && $("inNightEnd")) {
      if ($("inNightEnd").value !== P.formatHhmm(base.NIGHT_THERMAL_END, 700)) return true;
    }
    if ($("inUvTargetMv") && !$("inUvTargetMv").disabled && base._UV_DISPLAY_MV > 0) {
      var uvRaw = String($("inUvTargetMv").value || "").trim();
      if (!uvRaw) return true;
      var uvCur = Math.round(Number(uvRaw));
      if (!isFinite(uvCur) || uvCur !== base._UV_DISPLAY_MV) return true;
    }
    return false;
  }

  function updateSavePill() {
    var on = !!state.dirty;
    var actions = $("topActions");
    var grp = $("topBtnGroup");
    var saveGrp = $("topSaveGroup");
    var discBtn = $("discardBtn");
    var saveBtn = $("saveConfBtn");
    if (!grp || !saveGrp) return;
    if (!on) U.blurIfInside(saveGrp);
    if (actions) actions.classList.toggle("has-save", on);
    grp.classList.toggle("has-save", on);
    if (on && saveGrp.offsetWidth > 0) {
      grp.style.setProperty("--save-shift", (saveGrp.offsetWidth + 6) + "px");
    }
    saveGrp.setAttribute("aria-hidden", on ? "false" : "true");
    if (discBtn) {
      discBtn.tabIndex = on ? 0 : -1;
      discBtn.disabled = !on || state.busy;
    }
    if (saveBtn) {
      saveBtn.tabIndex = on ? 0 : -1;
      saveBtn.disabled = !on || state.busy;
    }
  }

  function updateCollapsibleBadges() {
    var trSum = $("trSummary");
    if (trSum) {
      var iv = $("inTrInterval") ? $("inTrInterval").value : "180";
      var sc = $("inTrSoc") ? $("inTrSoc").value : "80";
      var mx = $("inTrMax") ? $("inTrMax").value : "8";
      trSum.textContent = (iv || "180") + "s · ≤" + (sc || "80") + "% · 最多 " + (mx || "8") + " 次";
    }
    var base = state.formBaseline;
    var trDirty = false, pidDirty = false;
    if (base) {
      for (var i = 0; i < C.FORM_FIELDS.length; i++) {
        var f = C.FORM_FIELDS[i];
        var el = $(f[1]);
        if (!el) continue;
        var curInt = Math.round(Number(String(el.value || "").trim()) * f[3]);
        if (!isFinite(curInt) || curInt !== base[f[0]]) {
          if (C.TR_KEYS[f[0]]) trDirty = true;
          else if (C.PID_KEYS[f[0]]) pidDirty = true;
        }
      }
    }
    if ($("trDirtyPill")) $("trDirtyPill").hidden = !trDirty;
    if ($("pidDirtyPill")) $("pidDirtyPill").hidden = !pidDirty;
  }

  function setDirty(on) {
    state.dirty = !!on;
    updateCollapsibleBadges();
    updateSavePill();
  }

  async function applyConfPairs(pairs, opts) {
    opts = opts || {};
    if (!opts.quiet) U.setBusy(true);
    B.bumpMutationGen();
    try {
      var quotedPairs = [];
      for (var pi = 0; pi < pairs.length; pi++) {
        if (!/^[A-Z][A-Z0-9_]*=[0-9]+$/.test(pairs[pi])) {
          U.toast("无效的参数格式: " + pairs[pi]);
          if (opts.onRollback) opts.onRollback();
          return false;
        }
        quotedPairs.push("'" + pairs[pi] + "'");
      }
      var res = await B.execAsync(B.sh("set_conf " + quotedPairs.join(" ")));
      var kv = P.parseKV(res.out);
      if (P.isCmdOk(res, kv)) {
        syncBaselineFromPairs(pairs);
        if (!opts.keepDirty) setDirty(isFormDirty());
        var saveMsg;
        if (kv.DEFERRED_HIGH_TEMP === "1") {
          saveMsg = "配置已保存；当前处于高温退回原厂状态，降温恢复后自动生效";
        } else if (kv.REPLUG_REQUIRED === "1") {
          saveMsg = "配置已保存，请物理重新拔插充电器使其生效";
        } else {
          saveMsg = kv.UV_POLICY_WARN ? "配置已生效" : "配置已应用并生效";
        }
        if (kv.UV_POLICY_WARN) {
          saveMsg += "；1% 超级省电策略未就绪 (" + kv.UV_POLICY_WARN + ")";
        }
        U.toast(saveMsg);
        if (!opts.deferStatus && B.getPendingMutationCount() <= 1) {
          root.CVCHG.status.loadStatus(true);
        }
        return true;
      } else {
        U.toast(P.formatCmdError(res, kv, "保存失败", state.status));
        if (opts.onRollback) opts.onRollback();
        if (!opts.deferStatus && opts.revertOnFail && B.getPendingMutationCount() <= 1) {
          root.CVCHG.status.loadStatus(true);
        }
        return false;
      }
    } finally {
      if (!opts.quiet) U.setBusy(false);
    }
  }

  function bindTuningEvents() {
    var panel = $("tab-tuning");
    if (panel) {
      var syncDirty = function () { setDirty(isFormDirty()); };
      panel.addEventListener("input", syncDirty, true);
      panel.addEventListener("change", syncDirty, true);
    }

    function togglePendingSwitch(switchId) {
      if (!state.status) return;
      U.setSwitch(switchId, !U.isSwitchOn(switchId));
      setDirty(isFormDirty());
    }

    function handleProtoSwitchClick(switchId) {
      if (!state.status) return;
      var el = $(switchId);
      if (el && el.disabled) return;
      var nextOn = !U.isSwitchOn(switchId);
      if (!nextOn) {
        var uAfter = switchId === "ufcsSwitch" ? false : U.isSwitchOn("ufcsSwitch");
        var vAfter = switchId === "voocSwitch" ? false : U.isSwitchOn("voocSwitch");
        var pAfter = switchId === "ppsSwitch" ? false : U.isSwitchOn("ppsSwitch");
        if (!uAfter && !vAfter && !pAfter) {
          U.toast("至少保留一种快充协议，不能同时关闭 UFCS / VOOC / PPS");
          return;
        }
      }
      if (!nextOn && switchId === "voocSwitch") {
        var pol = P.getPolicy(state.status);
        if (pol.ufcsLtSvooc) {
          U.openModal(
            "低 UFCS 机型禁用 SVOOC 提示",
            "当前机型原厂私有 UFCS 上限约 " + pol.ufcsMaxW + "W（" + pol.capMax + "mA），明显低于 SVOOC 的 " + pol.svoocMaxW + "W。禁用 SVOOC 后使用原厂充电器会大幅降速；建议保持 SVOOC 开启或改用第三方 PPS。确定仍要禁用 SVOOC 吗？",
            function () { togglePendingSwitch("voocSwitch"); },
            false
          );
          return;
        }
      }
      togglePendingSwitch(switchId);
    }

    U.onEl("ufcsSwitch", "click", function () { handleProtoSwitchClick("ufcsSwitch"); });
    U.onEl("voocSwitch", "click", function () { handleProtoSwitchClick("voocSwitch"); });
    U.onEl("ppsSwitch", "click", function () { handleProtoSwitchClick("ppsSwitch"); });
    U.onEl("pps55wSwitch", "click", function () {
      var curOn = U.isSwitchOn("pps55wSwitch");
      if (!state.status || state.status.POLICY_PPS_55W_UNLOCKABLE !== "1" || (!curOn && state.status.HOOK_LOADED !== "1")) return;
      var nextOn = !curOn;
      U.setSwitch("pps55wSwitch", nextOn);
      var capEl = $("inPpsCapMax");
      if (nextOn && capEl) {
        var curPpsCap = P.num(capEl.value, 3000);
        if (curPpsCap <= 3000) {
          pps55wAutoBumpedFrom = capEl.value;
          capEl.value = "5000";
          U.toast("已同步将待保存的 PPS_CAP_MAX 提升至 5000mA，点击应用生效");
        }
      } else if (!nextOn && capEl && pps55wAutoBumpedFrom !== null && capEl.value === "5000") {
        capEl.value = pps55wAutoBumpedFrom;
        pps55wAutoBumpedFrom = null;
      }
      setDirty(isFormDirty());
    });
    U.onEl("inPpsCapMax", "input", function () { pps55wAutoBumpedFrom = null; });
    U.onEl("timerResetSwitch", "click", function () { togglePendingSwitch("timerResetSwitch"); });
    U.onEl("nightThermalSwitch", "click", function () { togglePendingSwitch("nightThermalSwitch"); });
    U.onEl("shellInjectSwitch", "click", function () {
      if (!state.status || state.status.CAPS_SHELL_INJECT === "0" || state.status.SHELL_INJECT_NODE_OK === "0") return;
      togglePendingSwitch("shellInjectSwitch");
    });
    U.onEl("bypassBuckSwitch", "click", function () {
      if (!state.status || state.status.CAPS_PLC_BUCK === "0" || state.status.PLC_FORCE_BUCK_NODE_OK === "0") return;
      togglePendingSwitch("bypassBuckSwitch");
    });
    U.onEl("uvUnlockSwitch", "click", function () {
      var uv = P.getUvInfo(state.status);
      if (!uv.supported) return;
      togglePendingSwitch("uvUnlockSwitch");
    });
    U.onEl("uvNoSuperPsSwitch", "click", function () {
      var uv = P.getUvInfo(state.status);
      if (!uv.supported) return;
      togglePendingSwitch("uvNoSuperPsSwitch");
    });
    U.onEl("inUvTargetMv", "input", function () {
      var uv = P.getUvInfo(state.status);
      syncUvBelowThrHint(uv);
    });
    U.onEl("cellSeriesGroup", "click", function (e) {
      if (!state.status) return;
      var btn = e.target && e.target.closest ? e.target.closest(".chip-btn[data-cell-series]") : null;
      if (!btn) return;
      var v = P.num(btn.getAttribute("data-cell-series"), 0);
      setSelectedCellSeries(v);
      setDirty(isFormDirty());
    });
    U.onEl("ladderSwitch", "click", function () {
      if (!state.status || state.status.HOOK_LOADED !== "1") return;
      var pol = P.getPolicy(state.status);
      var curOn = U.isSwitchOn("ladderSwitch");
      var curPpsSp = P.num($("inPpsSetpoint") ? $("inPpsSetpoint").value : "", P.num(state.status.CFG_PPS_SETPOINT, pol.fvDefault - 10));
      if (curOn && curPpsSp > pol.ppsValMax) {
        U.setSwitch("ladderSwitch", false);
        if (state.hvUnlocked && $("inPpsSetpoint")) {
          $("inPpsSetpoint").value = String(pol.ppsClamp);
          U.toast("已同步将待保存的 PPS_SETPOINT 降至 " + pol.ppsClamp + "mV，点击应用生效");
        } else {
          U.toast("关闭阶梯钩子时请同时解锁并将 PPS_SETPOINT 降至 ≤" + pol.ppsValMax + "mV 后点击应用");
        }
        setDirty(isFormDirty());
        return;
      }
      togglePendingSwitch("ladderSwitch");
    });
    U.onEl("fullHookSwitch", "click", function () {
      if (!state.status || state.status.HOOK_LOADED !== "1") return;
      togglePendingSwitch("fullHookSwitch");
    });

    U.onEl("ladderResetBtn", "click", function () {
      if (state.busy) return;
      B.enqueueMutation(async function () {
        U.setBusy(true);
        B.bumpMutationGen();
        try {
          var res = await B.execAsync(B.sh("set_hook reset 1"));
          var kv = P.parseKV(res.out);
          if (!P.isCmdOk(res, kv)) {
            U.toast(P.formatCmdError(res, kv, "重置阶梯钩子失败", state.status));
            await root.CVCHG.status.loadStatus(true);
            return;
          }
          U.toast("已清除停止改写标记，重插充电器后生效");
          await root.CVCHG.status.loadStatus(true);
        } finally { U.setBusy(false); }
      });
    });

    U.onEl("inWarnZone", "input", function () {
      var w = Number(String(this.value || "").trim());
      if (isFinite(w) && w >= 4200 && w <= 4580) {
        syncFsRecoverMax(Math.round(w));
      }
    });

    U.onEl("discardBtn", "click", function () {
      restoreAllFieldsFromBaseline();
      setDirty(false);
      root.CVCHG.status.loadStatus(true);
      U.toast("已撤销未保存修改");
    });

    // Tab 1 增量保存：先做完整前端范围与跨键预校验，再仅提交相对 formBaseline 变更的键
    U.onEl("saveConfBtn", "click", function () {
      if (!state.status || state.busy) return;
      var base = state.formBaseline || {};
      var vals = {};
      var pairs = [];

      for (var sIdx = 0; sIdx < C.FORM_FIELDS.length; sIdx++) {
        var f = C.FORM_FIELDS[sIdx];
        var key = f[0], inputId = f[1], label = f[2], scale = f[3], defVal = f[4], isHv = f[5];
        if (isHv && !state.hvUnlocked) {
          vals[key] = base[key] !== undefined ? base[key] : defVal;
          continue;
        }
        var val = readNumInput(inputId, label, scale);
        if (val === null) return;
        vals[key] = val;
        if (base[key] === undefined || val !== base[key]) {
          pairs.push(key + "=" + val);
        }
      }

      for (var wIdx = 0; wIdx < C.SWITCH_FIELDS.length; wIdx++) {
        var sf = C.SWITCH_FIELDS[wIdx];
        var sKey = sf[0], swId = sf[1], sDef = sf[2];
        var sVal = U.isSwitchOn(swId) ? 1 : 0;
        vals[sKey] = sVal;
        var baseSw = base[sKey] !== undefined ? base[sKey] : sDef;
        if (sVal !== baseSw) {
          pairs.push(sKey + "=" + sVal);
        }
      }

      var csCur = getSelectedCellSeries();
      vals.CELL_SERIES = csCur;
      var csBase = base.CELL_SERIES !== undefined ? base.CELL_SERIES : 0;
      if (csCur !== csBase) {
        pairs.push("CELL_SERIES=" + csCur);
      }

      var nStart = parseHhmmInput("inNightStart", "夜间开始时间");
      var nEnd = parseHhmmInput("inNightEnd", "夜间结束时间");
      if (nStart === null || nEnd === null) return;
      vals.NIGHT_THERMAL_START = nStart;
      vals.NIGHT_THERMAL_END = nEnd;
      if (base.NIGHT_THERMAL_START === undefined || nStart !== base.NIGHT_THERMAL_START) {
        pairs.push("NIGHT_THERMAL_START=" + nStart);
      }
      if (base.NIGHT_THERMAL_END === undefined || nEnd !== base.NIGHT_THERMAL_END) {
        pairs.push("NIGHT_THERMAL_END=" + nEnd);
      }
      var touchedNightWin = (base.NIGHT_THERMAL_START === undefined || nStart !== base.NIGHT_THERMAL_START)
        || (base.NIGHT_THERMAL_END === undefined || nEnd !== base.NIGHT_THERMAL_END);

      var uvInfo = P.getUvInfo(state.status);
      var touchedUv = (vals.UV_UNLOCK_ENABLE !== (base.UV_UNLOCK_ENABLE !== undefined ? base.UV_UNLOCK_ENABLE : 0))
        || (vals.UV_NO_SUPER_PS !== (base.UV_NO_SUPER_PS !== undefined ? base.UV_NO_SUPER_PS : 1));
      vals.UV_TARGET_MV = base.UV_TARGET_MV !== undefined ? base.UV_TARGET_MV : 0;
      if (uvInfo.supported && $("inUvTargetMv") && !$("inUvTargetMv").disabled) {
        var uvVal = readNumInput("inUvTargetMv", "目标关机电压", 1);
        if (uvVal === null) return;
        if (base._UV_DISPLAY_MV > 0 && uvVal !== base._UV_DISPLAY_MV) {
          vals.UV_TARGET_MV = uvVal;
          pairs.push("UV_TARGET_MV=" + uvVal);
          touchedUv = true;
        } else if (vals.UV_UNLOCK_ENABLE === 1 && base.UV_TARGET_MV === 0 && uvVal !== uvInfo.defaultTarget) {
          vals.UV_TARGET_MV = uvVal;
          pairs.push("UV_TARGET_MV=" + uvVal);
          touchedUv = true;
        }
      }

      var pol = P.getPolicy(state.status);
      var errMsg = P.validateConfBeforeSave(vals, pol, {
        touchedNightWin: touchedNightWin,
        touchedUv: touchedUv,
        uvInfo: uvInfo
      });
      if (errMsg) {
        U.toast(errMsg);
        return;
      }

      if (pairs.length === 0) {
        setDirty(false);
        U.toast("没有需要保存的改动");
        return;
      }

      B.enqueueMutation(function () { return applyConfPairs(pairs); });
    });

    U.onEl("unlockHvSwitch", "click", function () {
      var hvBox = $("hvFields");
      if (state.hvUnlocked) {
        state.hvUnlocked = false;
        U.setSwitch("unlockHvSwitch", false);
        var hvInputs = hvBox ? hvBox.querySelectorAll("input") : [];
        for (var i = 0; i < hvInputs.length; i++) hvInputs[i].disabled = true;
        restoreHvFieldsFromBaseline();
        var stillDirty = isFormDirty();
        setDirty(stillDirty);
        U.toast(stillDirty ? "已锁定高压参数并放弃高压改动（其他未保存改动已保留）" : "已锁定高压参数，未保存的高压改动已放弃");
        return;
      }
      U.openModal("解锁高压保护参数", "修改 SETPOINT / PPS_SETPOINT / HARD_RED / FAILSAFE 直接影响电芯过压保护边界，建议保持默认基线。确认解锁编辑？", function () {
        state.hvUnlocked = true;
        U.setSwitch("unlockHvSwitch", true);
        var hvInputs = hvBox ? hvBox.querySelectorAll("input") : [];
        for (var i = 0; i < hvInputs.length; i++) hvInputs[i].disabled = false;
      }, true);
    });

    // COUI 24 小时制滚轮时间选择器绑定（替代 WebView 原生时钟）
    var bindTimeTrigger = function (id, title) {
      var el = $(id);
      if (!el) return;
      el.addEventListener("click", function (e) {
        e.preventDefault();
        el.blur();
        openTimePicker(id, title);
      });
      el.addEventListener("keydown", function (e) {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          el.blur();
          openTimePicker(id, title);
        }
      });
    };
    bindTimeTrigger("inNightStart", "夜间开始时间");
    bindTimeTrigger("inNightEnd", "夜间结束时间");
    U.onEl("timePickerOkBtn", "click", confirmTimePicker);
    U.onEl("timePickerCancelBtn", "click", closeTimePicker);
    U.onEl("timePickerBackdrop", "click", function (e) {
      if (e.target === $("timePickerBackdrop")) closeTimePicker();
    });
    U.onEl("timePickerPresets", "click", function (e) {
      var btn = e.target.closest ? e.target.closest(".chip-btn") : null;
      if (!btn) return;
      var m = /^(\d{2}):(\d{2})$/.exec(btn.getAttribute("data-time") || "");
      if (m) scrollTimePickerTo(Number(m[1]), Number(m[2]), true);
    });
    var bindTpWheel = function (colId, count, kind) {
      var col = $(colId);
      if (!col) return;
      var onStart = function (e) {
        if (e && e.pointerType === "touch") return;
        tpTouching[kind] = true;
        tpTargetVal[kind] = null;
        if (tpRecenterTimers[kind]) { clearTimeout(tpRecenterTimers[kind]); tpRecenterTimers[kind] = 0; }
      };
      var onEnd = function (e) {
        if (e && e.pointerType === "touch") return;
        if (!tpTouching[kind]) return;
        tpTouching[kind] = false;
        scheduleTpRecenter(colId, count, kind);
      };
      col.addEventListener("touchstart", onStart, { passive: true });
      col.addEventListener("pointerdown", onStart, { passive: true });
      col.addEventListener("touchend", onEnd, { passive: true });
      col.addEventListener("touchcancel", onEnd, { passive: true });
      col.addEventListener("pointerup", onEnd, { passive: true });
      col.addEventListener("pointercancel", onEnd, { passive: true });
      col.addEventListener("scroll", function () {
        scheduleTpRecenter(colId, count, kind);
        if (tpScrollRaf) return;
        tpScrollRaf = requestAnimationFrame(function () {
          tpScrollRaf = 0;
          syncTimePickerFromScroll();
        });
      }, { passive: true });
      col.addEventListener("scrollend", function () {
        tpTargetVal[kind] = null;
        recenterTpColIfNeeded(colId, count, kind);
        syncTimePickerFromScroll();
      }, { passive: true });
      col.addEventListener("click", function (e) {
        var it = e.target.closest ? e.target.closest(".tp-item") : null;
        if (!it) return;
        var idx = Number(it.getAttribute("data-idx"));
        var val = Number(it.getAttribute("data-val"));
        if (!isFinite(idx) || !isFinite(val)) return;
        tpTargetVal[kind] = val;
        if (kind === "h") tpHour = val;
        else tpMin = val;
        updateTimePickerUI();
        if (col.scrollTo) col.scrollTo({ top: idx * C.TP_ITEM_H, behavior: "smooth" });
        else col.scrollTop = idx * C.TP_ITEM_H;
        scheduleTpRecenter(colId, count, kind);
      });
    };
    bindTpWheel("timePickerHourCol", 24, "h");
    bindTpWheel("timePickerMinCol", 60, "m");
  }

  root.CVCHG.tuning = {
    syncPolicyConstraints: syncPolicyConstraints,
    syncFsRecoverMax: syncFsRecoverMax,
    openTimePicker: openTimePicker,
    closeTimePicker: closeTimePicker,
    fillTuningForm: fillTuningForm,
    restoreAllFieldsFromBaseline: restoreAllFieldsFromBaseline,
    isFormDirty: isFormDirty,
    updateSavePill: updateSavePill,
    setDirty: setDirty,
    applyConfPairs: applyConfPairs,
    bindTuningEvents: bindTuningEvents
  };
})(window);
