/* cvchg WebUI CSV 会话列表、概览折线图、多轴交互详情图与实时刷新 */
(function (root) {
  "use strict";

  var C = root.CVCHG.constants;
  var P = root.CVCHG.parsers;
  var state = root.CVCHG.state;
  var B = root.CVCHG.bridge;
  var U = root.CVCHG.ui;
  var $ = U.$;

  var csvDetailPlot = null;
  var scrubX = 0;
  var scrubPending = false;
  var csvScrubEls = null;
  var csvReadoutEls = null;
  var csvLoadGen = 0;
  var lastCtlPhase = "";
  var lastWiredOnline = "";
  var lastCsvRefreshMs = 0;
  var liveCsvRefreshing = false;
  var pendingEndedCsvRefresh = false;
  var csvDoneRefreshTimer = null;

  function dSvgRect(svg) {
    try { return svg.getBoundingClientRect(); } catch (e) { return { left: 0, width: 0 }; }
  }

  function resetCsvUiEmpty(msg) {
    csvLoadGen++;
    state.csvDetail = null;
    state.csvPoints = [];
    var statsHost = $("csvStats");
    if (statsHost) {
      var frag = document.createDocumentFragment();
      var placeholders = ["点数 —", "峰值功率 —", "峰值温度 —", "Reset —"];
      for (var i = 0; i < placeholders.length; i++) {
        var sp = document.createElement("span");
        sp.textContent = placeholders[i];
        frag.appendChild(sp);
      }
      statsHost.replaceChildren(frag);
    }
    if ($("csvSvg")) {
      $("csvSvg").setAttribute("preserveAspectRatio", "xMidYMid meet");
      var textEl = document.createElementNS("http://www.w3.org/2000/svg", "text");
      textEl.setAttribute("x", "170");
      textEl.setAttribute("y", "78");
      textEl.setAttribute("text-anchor", "middle");
      textEl.setAttribute("fill", "var(--coui-text-muted)");
      textEl.setAttribute("font-size", "12");
      textEl.textContent = msg || "暂无充电会话记录";
      $("csvSvg").replaceChildren(textEl);
    }
  }

  function updateCsvActionButtons(hasCsv) {
    if ($("exportCsvBtn")) $("exportCsvBtn").disabled = !hasCsv;
    if ($("deleteCsvBtn")) $("deleteCsvBtn").disabled = !hasCsv;
  }

  function syncCsvSheet(parsed, current) {
    var list = parsed.visible;
    var emptyCount = parsed.empty.length;

    var toggleBtn = $("csvFilterToggle");
    if (toggleBtn) {
      toggleBtn.classList.toggle("active", !!state.filterEmptyCsv);
      toggleBtn.setAttribute("aria-pressed", state.filterEmptyCsv ? "true" : "false");
      toggleBtn.textContent = state.filterEmptyCsv
        ? (emptyCount > 0 ? ("过滤 1 行空会话 · 已隐藏 " + emptyCount + " 份") : "过滤 1 行空会话")
        : "过滤 1 行空会话";
    }
    var pruneBtn = $("pruneEmptyCsvBtn");
    if (pruneBtn) {
      pruneBtn.hidden = emptyCount === 0;
      if (emptyCount > 0) pruneBtn.textContent = "清理 " + emptyCount + " 份空记录";
    }

    var box = $("csvOptions");
    if (box) {
      var frag = document.createDocumentFragment();
      if (!list.length && emptyCount > 0) {
        var tip = document.createElement("div");
        tip.className = "csv-empty-tip";
        tip.textContent = "已自动隐藏 " + emptyCount + " 份未接管 1 行会话；关闭上方过滤可查看，或点击右侧清理";
        frag.appendChild(tip);
      }
      for (var i = 0; i < list.length; i++) {
        var nm = list[i].name, rows = list[i].rows;
        var rowWrap = document.createElement("div");
        rowWrap.className = "csv-opt-row";
        var btn = document.createElement("button");
        btn.type = "button";
        btn.className = "csv-opt";
        btn.setAttribute("role", "option");
        btn.setAttribute("data-v", nm);
        btn.setAttribute("aria-selected", nm === current ? "true" : "false");
        btn.innerHTML = '<span class="coui-radio" aria-hidden="true"></span>' +
          '<span class="csv-opt__text"><span class="csv-opt__title"></span><span class="csv-opt__summary"></span></span>';
        btn.querySelector(".csv-opt__title").textContent = nm;
        btn.querySelector(".csv-opt__summary").textContent = rows + " 行" + (rows <= 1 ? " · 未接管空记录" : "");
        var delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "csv-opt__del";
        delBtn.setAttribute("data-del", nm);
        delBtn.setAttribute("aria-label", "删除 " + nm);
        delBtn.setAttribute("title", "删除此记录");
        delBtn.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
          '<polyline points="3 6 5 6 21 6"></polyline>' +
          '<path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"></path>' +
          '<path d="M10 11v6"></path><path d="M14 11v6"></path>' +
          '<path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"></path></svg>';
        rowWrap.appendChild(btn);
        rowWrap.appendChild(delBtn);
        frag.appendChild(rowWrap);
      }
      box.replaceChildren(frag);
    }
    U.setText("csvSelectValue", current || "—");
    var sm = $("csvSelectSummary");
    if (sm) {
      var cur = null;
      for (var m = 0; m < list.length; m++) if (list[m].name === current) cur = list[m];
      if (cur) {
        sm.textContent = "共 " + list.length + " 份会话" + (state.filterEmptyCsv && emptyCount > 0 ? ("\n已隐藏 " + emptyCount + " 份空会话") : "");
      } else if (emptyCount > 0) {
        sm.textContent = "已过滤 " + emptyCount + " 份 1 行空记录 · 点此管理";
      } else {
        sm.textContent = "暂无充电会话记录";
      }
    }
    return current || "";
  }

  function markCsvSelected() {
    var cur = state.selectedCsv || "";
    var box = $("csvOptions");
    if (box) {
      var opts = box.querySelectorAll(".csv-opt");
      for (var i = 0; i < opts.length; i++) {
        opts[i].setAttribute("aria-selected", opts[i].getAttribute("data-v") === cur ? "true" : "false");
      }
    }
    U.setText("csvSelectValue", cur || "—");
  }

  function openCsvSheet() {
    var layer = $("csvSheet");
    if (!layer || !state.csvRawLines.length) { U.toast("暂无充电会话记录"); return; }
    markCsvSelected();
    if ($("csvSelectTrigger")) $("csvSelectTrigger").setAttribute("aria-expanded", "true");
    U.openSheetMask("csvSheet", "csvSheetPanel");
    requestAnimationFrame(function () {
      var box = $("csvOptions");
      var cur = box ? box.querySelector('[aria-selected="true"]') : null;
      if (cur && cur.scrollIntoView) cur.scrollIntoView({ block: "center" });
    });
  }

  function closeCsvSheet() {
    U.closeSheetMask("csvSheet", "csvSheetPanel");
    if ($("csvSelectTrigger")) $("csvSelectTrigger").setAttribute("aria-expanded", "false");
  }

  function renderCsvSelectFromLines(lines, preferLatest) {
    var csvLines = [];
    for (var i = 0; i < lines.length; i++) {
      if (lines[i].indexOf("CSV=") === 0) csvLines.push(lines[i]);
    }
    state.csvRawLines = csvLines;
    var filterKey = (state.filterEmptyCsv ? "F1:" : "F0:") + csvLines.join("\n");
    if (filterKey === state.lastCsvListKey) {
      if (preferLatest && !state.userPinnedHistoryCsv && state.lastTopCsv && state.selectedCsv !== state.lastTopCsv) {
        state.selectedCsv = state.lastTopCsv;
      }
      updateCsvActionButtons(!!state.selectedCsv);
      markCsvSelected();
      return state.selectedCsv;
    }
    state.lastCsvListKey = filterKey;

    var parsed = P.parseCsvListEntries(csvLines, state.filterEmptyCsv);
    var vis = parsed.visible;
    var nextTop = vis.length > 0 ? vis[0].name : "";
    state.lastTopCsv = nextTop;
    if (vis.length > 0) {
      var keep = false;
      if (state.selectedCsv && !(preferLatest && !state.userPinnedHistoryCsv)) {
        for (var k = 0; k < vis.length; k++) {
          if (vis[k].name === state.selectedCsv) { keep = true; break; }
        }
      }
      if (!keep) {
        state.selectedCsv = nextTop;
        state.userPinnedHistoryCsv = false;
      }
      updateCsvActionButtons(true);
    } else {
      state.selectedCsv = "";
      state.userPinnedHistoryCsv = false;
      updateCsvActionButtons(false);
      resetCsvUiEmpty(parsed.empty.length ? ("已过滤 " + parsed.empty.length + " 份 1 行空会话") : undefined);
    }
    syncCsvSheet(parsed, state.selectedCsv);
    return state.selectedCsv;
  }

  function renderCsvDetailKpis(kv, points) {
    var grid = $("csvDetailGrid");
    if (!grid) return;
    var proto = C.PROTO_MAP[kv.PROTO] || (kv.PROTO || "—");
    var durS = P.num(kv.DURATION_S, 0);
    var startSoc = P.num(kv.START_SOC, points.length ? points[0].soc : 0);
    var endSoc = P.num(kv.END_SOC, points.length ? points[points.length - 1].soc : 0);
    var dSoc = endSoc - startSoc;
    var ah = P.num(kv.CHARGE_AH, 0).toFixed(3);
    var wh = P.num(kv.CHARGE_WH, 0).toFixed(2);
    var minV = (P.num(kv.MIN_VBAT_MV, 0) / 1000).toFixed(3);
    var maxV = (P.num(kv.MAX_VBAT_MV, 0) / 1000).toFixed(3);
    var peakVbus = (P.num(kv.PEAK_VBUS_MV, 0) / 1000).toFixed(1);
    var fccRaw = kv.EST_FCC_AH || "NA";
    var fccVal = fccRaw !== "NA" ? ("~" + fccRaw + " Ah") : "不足以估算";
    var cvSocRaw = kv.CV_ONLY_SOC || "NA";
    var cvSuffix = cvSocRaw !== "NA" ? (" · CV " + cvSocRaw + "% 触发") : "";
    var badRows = P.num(kv.BAD_ROWS, 0);

    var frag = document.createDocumentFragment();
    frag.appendChild(U.createKvCell("充电耗时 · 协议", P.fmtDuration(durS) + " · " + proto, "有效样本 " + P.valOr(kv.ROWS, points.length) + " 点"));
    frag.appendChild(U.createKvCell("SOC 变化", startSoc + "% → " + endSoc + "%", "净充入 " + (dSoc >= 0 ? "+" : "") + dSoc + "%"));
    frag.appendChild(U.createKvCell("估算充入电量", ah + " Ah", wh + " Wh (梯形积分)"));
    frag.appendChild(U.createKvCell("峰值功率 / 电流", P.valOr(kv.PEAK_W, "0.0") + " W · " + P.valOr(kv.PEAK_MA, "0") + " mA", "最低 " + P.valOr(kv.MIN_W, "0.0") + " W · " + P.valOr(kv.MIN_MA, "0") + " mA"));
    frag.appendChild(U.createKvCell("温区与电压区间", P.valOr(kv.MIN_T, "0.0") + "~" + P.valOr(kv.PEAK_T, "0.0") + " °C", minV + "~" + maxV + "V · VBUS≤" + peakVbus + "V"));
    frag.appendChild(U.createKvCell("等效容量与事件", fccVal, "保护 " + P.valOr(kv.PROTECT_HITS, 0) + " · TR " + P.valOr(kv.TIMER_DONE, 0) + cvSuffix + (badRows > 0 ? " · 坏行 " + badRows + " 已跳过" : "")));
    grid.replaceChildren(frag);
  }

  // 多量纲策略：左轴为整包功率(W，按 1S/2S 拓扑计算)；其余指标归一化显示（电流 0~峰值档、温度 20℃ 档、SOC 0~100%、单芯电压 2.8~5.0V）
  function buildScrubOverlay(svg) {
    var g = document.createElementNS("http://www.w3.org/2000/svg", "g");
    g.setAttribute("id", "csvScrubGroup");
    var line = document.createElementNS("http://www.w3.org/2000/svg", "line");
    line.setAttribute("stroke", "var(--coui-text-muted)");
    line.setAttribute("stroke-width", "1.2");
    line.setAttribute("stroke-dasharray", "3 2");
    line.style.display = "none";
    g.appendChild(line);
    var dots = {};
    for (var i = 0; i < C.CSV_SERIES_META.length; i++) {
      var k = C.CSV_SERIES_META[i].key;
      var cir = document.createElementNS("http://www.w3.org/2000/svg", "circle");
      cir.setAttribute("r", "3.6");
      cir.setAttribute("fill", C.CSV_SERIES_META[i].color);
      cir.setAttribute("stroke", "var(--coui-card)");
      cir.setAttribute("stroke-width", "1.5");
      cir.style.display = "none";
      g.appendChild(cir);
      dots[k] = cir;
    }
    svg.appendChild(g);
    csvScrubEls = { g: g, line: line, dots: dots };
  }

  function syncSeriesChipsUi() {
    var bar = $("csvSeriesBar");
    if (!bar) return;
    var btns = bar.querySelectorAll(".series-chip");
    for (var i = 0; i < btns.length; i++) {
      var k = btns[i].getAttribute("data-series");
      btns[i].classList.toggle("active", !!state.csvSeries[k]);
    }
  }

  function buildReadoutDom() {
    var box = $("csvDetailReadout");
    if (!box) return;
    var frag = document.createDocumentFragment();
    var top = document.createElement("div");
    top.className = "readout-top";
    var timeEl = document.createElement("span");
    var noteEl = document.createElement("span");
    noteEl.className = "readout-note";
    noteEl.hidden = true;
    top.appendChild(timeEl);
    top.appendChild(noteEl);
    var metrics = document.createElement("div");
    metrics.className = "readout-metrics";
    var vals = {};
    var spec = [["power", "功率(包)", "W"], ["ibat", "电流", "mA"], ["vbat", "单芯电压", "V"], ["temp", "温度", "°C"], ["vbus", "VBUS", "V"], ["target", "目标电流", "mA"]];
    for (var i = 0; i < spec.length; i++) {
      var wrap = document.createElement("span");
      var em = document.createElement("span");
      em.textContent = spec[i][1] + " ";
      var b = document.createElement("b");
      wrap.appendChild(em);
      wrap.appendChild(b);
      metrics.appendChild(wrap);
      vals[spec[i][0]] = b;
    }
    frag.appendChild(top);
    frag.appendChild(metrics);
    box.replaceChildren(frag);
    csvReadoutEls = { box: box, timeEl: timeEl, noteEl: noteEl, vals: vals };
  }

  function renderCsvDetailChart() {
    var svg = $("csvDetailSvg");
    if (!svg) return;
    var detail = state.csvDetail;
    var points = detail ? detail.points : [];
    var kv = detail ? detail.kv : {};
    if (!points.length) {
      csvDetailPlot = null;
      csvScrubEls = null;
      svg.innerHTML = '<text x="180" y="102" text-anchor="middle" fill="var(--coui-text-muted)" font-size="12">该会话暂无有效采样点</text>';
      updateCsvScrubVisual();
      return;
    }
    var active = [];
    for (var si = 0; si < C.CSV_SERIES_META.length; si++) {
      if (state.csvSeries[C.CSV_SERIES_META[si].key]) active.push(C.CSV_SERIES_META[si]);
    }
    if (!active.length) active.push(C.CSV_SERIES_META[0]);

    var W = 360, H = 198, padL = 21, padR = 10, padT = 27, padB = 20;
    var plotW = W - padL - padR, plotH = H - padT - padB;

    var maxP = 0, maxI = 0;
    for (var k = 0; k < points.length; k++) {
      if (points[k].power > maxP) maxP = points[k].power;
      if (points[k].ibat > maxI) maxI = points[k].ibat;
    }
    maxP = Math.max(maxP, P.num(kv.PEAK_W, 0));
    var axP = P.niceCeil(maxP * 1.06, [20, 30, 40, 60, 80, 100, 120, 140, 160, 200]);
    var domains = {
      temp: P.tempBucketDomain(points),
      soc: { lo: 0, hi: 100 },
      vbat: { lo: 2.8, hi: 5.0 },
      current: { lo: 0, hi: P.niceCeil(Math.max(1000, maxI * 1.05), [2000, 4000, 6000, 8000, 10000, 12000, 14000]) }
    };

    var t0 = points[0].ts, t1 = points[points.length - 1].ts;
    var useTs = points.length > 1 && t1 > t0 && t0 > 0;
    var px = [], ysArr = {};
    for (var aj = 0; aj < active.length; aj++) ysArr[active[aj].key] = [];
    for (var p2 = 0; p2 < points.length; p2++) {
      var pt = points[p2];
      var rx = points.length === 1 ? 0.5 : (useTs ? ((pt.ts - t0) / (t1 - t0)) : (p2 / (points.length - 1)));
      rx = Math.max(0, Math.min(1, rx));
      var x = padL + rx * plotW;
      px.push(x);
      for (var aj2 = 0; aj2 < active.length; aj2++) {
        var mm = active[aj2], val, ry;
        if (mm.key === "power") { val = pt.power; ry = val / axP; }
        else { var d = domains[mm.key] || { lo: 0, hi: 1 }; val = P.getSeriesVal(pt, mm.key); ry = (val - d.lo) / (d.hi - d.lo || 1); }
        ry = Math.max(0, Math.min(1, ry));
        var yy2 = (mm.key === "power") ? (H - padB - ry * plotH) : (padT + (1 - ry) * plotH * 0.92);
        ysArr[mm.key].push(yy2);
      }
    }
    csvDetailPlot = { W: W, H: H, padL: padL, padR: padR, padT: padT, padB: padB, active: active, px: px, ys: ysArr, rect: null };

    var html = [];
    for (var g2 = 0; g2 <= 4; g2++) {
      var gy = padT + (g2 / 4) * plotH;
      html.push('<line x1="' + padL + '" y1="' + gy.toFixed(1) + '" x2="' + (W - padR) + '" y2="' + gy.toFixed(1) + '" stroke="var(--coui-divider)" stroke-width="1"/>');
    }
    if (state.csvSeries.power) {
      for (var gl = 0; gl <= 4; gl++) {
        var lv = axP * (4 - gl) / 4;
        html.push('<text x="' + (padL - 4) + '" y="' + (padT + (gl / 4) * plotH + 3).toFixed(1) + '" text-anchor="end" fill="var(--coui-text-muted)" font-size="9">' + Math.round(lv) + '</text>');
      }
      html.push('<text x="2" y="9" text-anchor="start" fill="var(--coui-text-muted)" font-size="9" font-weight="600">功率 W</text>');
    }

    for (var ci = 0; ci < active.length; ci++) {
      var m2 = active[ci];
      var buf = [];
      for (var ii = 0; ii < points.length; ii++) {
        buf.push(px[ii].toFixed(1) + "," + ysArr[m2.key][ii].toFixed(1));
      }
      html.push('<polyline fill="none" stroke="' + m2.color + '" stroke-width="' + (m2.key === "power" ? 1.6 : 1.1) + '" stroke-linejoin="round" stroke-linecap="round" points="' + buf.join(" ") + '"/>');
    }

    var placed = [];
    for (var ti = 0; ti < active.length; ti++) {
      var mm2 = active[ti];
      var hiIdx = -1, loIdx = -1, hiV = -Infinity, loV = Infinity;
      for (var qi = 0; qi < points.length; qi++) {
        var qv = P.getSeriesVal(points[qi], mm2.key);
        if (qv > hiV) { hiV = qv; hiIdx = qi; }
        if (qv < loV) { loV = qv; loIdx = qi; }
      }
      var tagAt = function (idx2, isMax) {
        if (idx2 < 0 || ysArr[mm2.key][idx2] === undefined) return;
        var yy = ysArr[mm2.key][idx2];
        var v = P.getSeriesVal(points[idx2], mm2.key);
        var txt = mm2.key === "power" ? v.toFixed(1) + "W"
          : mm2.key === "current" ? Math.round(v) + "mA"
          : mm2.key === "temp" ? v.toFixed(1) + "℃"
          : mm2.key === "soc" ? Math.round(v) + "%"
          : v.toFixed(3) + "V";
        html.push('<circle cx="' + px[idx2].toFixed(1) + '" cy="' + yy.toFixed(1) + '" r="2.4" fill="' + mm2.color + '"/>');
        var tx = Math.max(padL + 20, Math.min(W - padR - 18, px[idx2]));
        var topL = padT + 4, botL = H - padB + 2;
        var ty = isMax ? (yy - 5) : (yy + 9);
        for (var attempt = 0; attempt < 4; attempt++) {
          var clash = false;
          for (var qq = 0; qq < placed.length; qq++) {
            if (Math.abs(placed[qq].y - ty) < 8 && Math.abs(placed[qq].x - tx) < 46) { clash = true; break; }
          }
          if (!clash) break;
          ty += isMax ? -9 : 9;
        }
        if (ty > botL) ty = yy - 5;
        if (ty < topL) ty = yy + 9;
        ty = Math.max(topL, Math.min(botL, ty));
        placed.push({ x: tx, y: ty });
        html.push('<text x="' + tx.toFixed(1) + '" y="' + ty.toFixed(1) + '" text-anchor="middle" fill="' + mm2.color + '" font-size="8" font-weight="700">' + txt + '</text>');
      };
      tagAt(hiIdx, true);
      if (loIdx !== hiIdx) tagAt(loIdx, false);
    }

    var xShort = (t1 - t0) < 120;
    var fmtX = function (ts) { var s = P.fmtClock(ts, false); return xShort ? s : s.slice(0, 5); };
    html.push('<text x="' + padL + '" y="' + (H - 5) + '" text-anchor="start" fill="var(--coui-text-muted)" font-size="9.5">' + fmtX(t0) + '</text>');
    if (points.length > 2) {
      var midTs = useTs ? (t0 + (t1 - t0) * 0.5) : points[Math.floor(points.length / 2)].ts;
      html.push('<text x="' + (padL + plotW / 2).toFixed(1) + '" y="' + (H - 5) + '" text-anchor="middle" fill="var(--coui-text-muted)" font-size="9.5">' + fmtX(midTs) + '</text>');
    }
    html.push('<text x="' + (W - padR) + '" y="' + (H - 5) + '" text-anchor="end" fill="var(--coui-text-muted)" font-size="9.5">' + fmtX(t1) + '</text>');

    if ($("csvAxisNote")) {
      var parts = [];
      if (state.csvSeries.power) parts.push("左轴 功率(包) 0–" + axP + "W");
      if (state.csvSeries.current) parts.push("电流 0–" + Math.round(domains.current.hi) + "mA");
      if (state.csvSeries.temp) parts.push("温度 " + domains.temp.lo + "–" + domains.temp.hi + "℃ 档");
      if (state.csvSeries.soc) parts.push("SOC 0–100%");
      if (state.csvSeries.vbat) parts.push("电压 2.8–5.0V(单芯)");
      $("csvAxisNote").textContent = "显示口径：" + parts.join("　·　");
    }

    svg.innerHTML = html.join("");
    buildScrubOverlay(svg);
  }

  function updateCsvScrubVisual() {
    var els = csvScrubEls;
    if (!els) { renderCsvDetailReadout(); return; }
    var plot = csvDetailPlot;
    var idx = state.csvScrubIdx;
    if (!plot || idx === null || idx < 0 || idx >= plot.px.length) {
      els.line.style.display = "none";
      for (var dk in els.dots) if (els.dots.hasOwnProperty(dk)) els.dots[dk].style.display = "none";
      renderCsvDetailReadout();
      return;
    }
    var xv = plot.px[idx];
    els.line.setAttribute("x1", xv.toFixed(1));
    els.line.setAttribute("x2", xv.toFixed(1));
    els.line.setAttribute("y1", plot.padT);
    els.line.setAttribute("y2", plot.H - plot.padB);
    els.line.style.display = "";
    var act = {};
    for (var i = 0; i < plot.active.length; i++) act[plot.active[i].key] = 1;
    for (var k2 in els.dots) {
      if (!els.dots.hasOwnProperty(k2)) continue;
      if (act[k2] && plot.ys[k2] && plot.ys[k2][idx] !== undefined) {
        els.dots[k2].setAttribute("cx", xv.toFixed(1));
        els.dots[k2].setAttribute("cy", plot.ys[k2][idx].toFixed(1));
        els.dots[k2].style.display = "";
      } else {
        els.dots[k2].style.display = "none";
      }
    }
    renderCsvDetailReadout();
  }

  function renderCsvDetailReadout() {
    if (!csvReadoutEls) buildReadoutDom();
    var R = csvReadoutEls;
    if (!R) return;
    var detail = state.csvDetail;
    var idx = state.csvScrubIdx;
    if (!detail || !detail.points.length || idx === null || idx < 0 || idx >= detail.points.length) {
      R.box.classList.remove("active");
      R.timeEl.textContent = "触摸图表查看详细数据";
      R.noteEl.hidden = true;
      for (var z in R.vals) if (R.vals.hasOwnProperty(z)) R.vals[z].textContent = "—";
      return;
    }
    var pt = detail.points[idx];
    R.box.classList.add("active");
    R.timeEl.textContent = P.fmtClock(pt.ts, false) + " · SOC " + pt.soc + "% · " + (C.PROTO_MAP[pt.chgtype] || (pt.chgtype || "—"));
    if (pt._nf === undefined) pt._nf = P.friendlyNote(pt.note);
    R.noteEl.textContent = pt._nf;
    R.noteEl.hidden = !pt._nf;
    R.vals.power.textContent = pt.power.toFixed(1);
    R.vals.ibat.textContent = pt.ibat;
    R.vals.vbat.textContent = (pt.vbat / 1000).toFixed(3);
    R.vals.temp.textContent = pt.temp.toFixed(1);
    R.vals.vbus.textContent = (pt.vbus / 1000).toFixed(2);
    R.vals.target.textContent = pt.target;
  }

  function openCsvModal() {
    var detail = state.csvDetail;
    if (!detail) {
      U.toast("暂无可分析的 CSV 会话");
      return;
    }
    var kv = detail.kv || {};
    var proto = C.PROTO_MAP[kv.PROTO] || (kv.PROTO || "—");
    var sClock = P.fmtClock(kv.START_TS, true);
    var eClock = P.fmtClock(kv.END_TS, false);
    $("csvModalKicker").textContent = "会话分析 · " + proto;
    $("csvModalTitle").textContent = (sClock !== "—" ? (sClock + " ~ " + eClock) : detail.file);
    $("csvModalSub").textContent = P.valOr(kv.ROWS, detail.points.length) + " 采样点 · 时长 " + P.fmtDuration(P.num(kv.DURATION_S, 0)) + " · " + detail.file;
    state.csvScrubIdx = null;
    syncSeriesChipsUi();
    renderCsvDetailKpis(kv, detail.points);
    try { renderCsvDetailChart(); } catch (e) { csvDetailPlot = null; }
    U.openSheetMask("csvModalBackdrop", "csvModalSheet");
  }

  function closeCsvModal() {
    state.csvScrubbing = false;
    scrubPending = false;
    if (csvDetailPlot) csvDetailPlot.rect = null;
    U.closeSheetMask("csvModalBackdrop", "csvModalSheet");
  }

  function scrubCsvAtClientX(clientX) {
    if (!csvDetailPlot || !csvDetailPlot.px || !csvDetailPlot.px.length) return;
    var svg = $("csvDetailSvg");
    if (!svg) return;
    var rect = csvDetailPlot.rect;
    if (!rect || !rect.width) { rect = dSvgRect(svg); csvDetailPlot.rect = rect; }
    if (!rect.width) return;
    var svgX = ((clientX - rect.left) / rect.width) * csvDetailPlot.W;
    var bestIdx = 0;
    var bestDist = Infinity;
    var pxs = csvDetailPlot.px;
    for (var i = 0; i < pxs.length; i++) {
      var d = Math.abs(pxs[i] - svgX);
      if (d < bestDist) {
        bestDist = d;
        bestIdx = i;
      }
    }
    if (state.csvScrubIdx !== bestIdx) {
      state.csvScrubIdx = bestIdx;
      updateCsvScrubVisual();
    }
  }

  function isFollowingLatestCsv() {
    if (!state.selectedCsv) return true;
    return !state.userPinnedHistoryCsv;
  }

  function scheduleEndedCsvRefresh() {
    pendingEndedCsvRefresh = true;
    if (csvDoneRefreshTimer) clearTimeout(csvDoneRefreshTimer);
    csvDoneRefreshTimer = setTimeout(function () {
      csvDoneRefreshTimer = null;
      if (!pendingEndedCsvRefresh) return;
      if (document.hidden || state.tab !== "overview" || state.csvScrubbing || state.busy ||
          U.isMaskOpen("csvModalBackdrop") || U.isMaskOpen("csvSheet")) {
        return;
      }
      if (!isFollowingLatestCsv()) return;
      pendingEndedCsvRefresh = false;
      lastCsvRefreshMs = Date.now();
      root.CVCHG.status.triggerLoadDiag(true, true);
    }, 1500);
  }

  function syncLiveCsvBaseline(d) {
    state.lastActiveCsv = P.isValidCsvName(d.ACTIVE_CSV || "") ? String(d.ACTIVE_CSV) : "";
    lastCtlPhase = String(d.CTL_PHASE || "");
    lastWiredOnline = String(d.WIRED_ONLINE || "");
    lastCsvRefreshMs = Date.now();
  }

  function maybeRefreshLiveCsv(d) {
    var curActiveCsv = P.isValidCsvName(d.ACTIVE_CSV || "") ? String(d.ACTIVE_CSV) : "";
    var curPhase = String(d.CTL_PHASE || "");
    var curOnline = String(d.WIRED_ONLINE || "");
    var wasCharging = state.lastActiveCsv !== "" || P.isActiveChargePhase(lastCtlPhase);
    var nowEnded = (state.lastActiveCsv !== "" && curActiveCsv === "") ||
      (P.isActiveChargePhase(lastCtlPhase) && !P.isActiveChargePhase(curPhase)) ||
      (wasCharging && lastWiredOnline === "1" && curOnline !== "1");
    var startedNewCsv = !!(curActiveCsv && curActiveCsv !== state.lastActiveCsv);

    state.lastActiveCsv = curActiveCsv;
    lastCtlPhase = curPhase;
    lastWiredOnline = curOnline;

    if (wasCharging && nowEnded) {
      scheduleEndedCsvRefresh();
      return;
    }

    if (document.hidden || state.tab !== "overview" || state.csvScrubbing || state.busy ||
        state.csvLoading || liveCsvRefreshing || U.isMaskOpen("csvModalBackdrop") || U.isMaskOpen("csvSheet")) {
      return;
    }

    if (pendingEndedCsvRefresh && !curActiveCsv && isFollowingLatestCsv()) {
      pendingEndedCsvRefresh = false;
      lastCsvRefreshMs = Date.now();
      root.CVCHG.status.triggerLoadDiag(true, true);
      return;
    }

    if (!curActiveCsv) return;

    if (startedNewCsv) {
      pendingEndedCsvRefresh = false;
      if (csvDoneRefreshTimer) { clearTimeout(csvDoneRefreshTimer); csvDoneRefreshTimer = null; }
      if (!state.userPinnedHistoryCsv) {
        lastCsvRefreshMs = Date.now();
        root.CVCHG.status.triggerLoadDiag(true, true, { skipSameCsv: true });
      }
      return;
    }

    if (!isFollowingLatestCsv()) return;
    var inPicker = false;
    var visibleReady = false;
    for (var i = 0; i < state.csvRawLines.length; i++) {
      var line = state.csvRawLines[i];
      if (line.indexOf("CSV=" + curActiveCsv + "|") === 0) {
        inPicker = true;
        var lp = line.split("|");
        visibleReady = !state.filterEmptyCsv || (lp.length >= 2 && P.num(lp[1], 0) > 1);
        break;
      }
    }
    var waitingNewVisible = curActiveCsv !== state.selectedCsv || !inPicker || !visibleReady;
    var now = Date.now();
    var minGap = waitingNewVisible ? C.LIVE_CSV_WAIT_MS : C.LIVE_CSV_REFRESH_MS;
    if (now - lastCsvRefreshMs < minGap) return;

    lastCsvRefreshMs = now;
    if (waitingNewVisible) {
      root.CVCHG.status.triggerLoadDiag(true, true, { skipSameCsv: true });
      return;
    }
    liveCsvRefreshing = true;
    var p = loadCsvData(curActiveCsv, { silent: true });
    p.then(function (ok) {
      liveCsvRefreshing = false;
      if (!ok) {
        root.CVCHG.status.triggerLoadDiag(true, true);
      }
    }, function () {
      liveCsvRefreshing = false;
    });
  }

  async function loadCsvData(filename, opts) {
    opts = opts || {};
    var silent = !!opts.silent;
    if (!filename) return false;
    if (!P.isValidCsvName(filename)) {
      if (!silent) U.toast("无效的记录文件名");
      return false;
    }
    var myGen = ++csvLoadGen;
    var res = await B.execAsync(B.sh("csv_read '" + filename + "'"));
    if (myGen !== csvLoadGen) return false;
    var kv = P.parseKV(res.out);
    if (!P.isCmdOk(res, kv)) {
      if (!silent) {
        resetCsvUiEmpty("读取充电记录失败");
        U.toast(P.formatCmdError(res, kv, "读取充电记录失败", state.status));
      }
      return false;
    }
    if (silent && state.csvScrubbing) return false;

    var protoLabel = C.PROTO_MAP[kv.PROTO] || (kv.PROTO || "—");
    var statsHost = $("csvStats");
    if (statsHost) {
      var statsFrag = document.createDocumentFragment();
      var statItems = [
        "点数 " + (kv.ROWS || 0),
        "峰值功率 " + (kv.PEAK_W || 0) + "W",
        "峰值温度 " + (kv.PEAK_T || 0) + "°C",
        protoLabel + " · TR " + (kv.TIMER_DONE || 0)
      ];
      for (var sIdx = 0; sIdx < statItems.length; sIdx++) {
        var sp = document.createElement("span");
        sp.textContent = statItems[sIdx];
        statsFrag.appendChild(sp);
      }
      statsHost.replaceChildren(statsFrag);
    }

    var rows = String(kv._BODY || "").trim().split(/\r?\n/).filter(Boolean);
    var fallbackSeries = (state.status && P.num(state.status.CELL_SERIES, 2) === 1) ? 1 : 2;
    var points = P.parseCsvPoints(rows, P.num(kv.CELL_SERIES, 0), fallbackSeries);
    state.csvDetail = { file: filename, kv: kv, points: points };
    state.csvPoints = points;
    renderCsvChart(points);
    if (!silent && U.isMaskOpen("csvModalBackdrop")) {
      openCsvModal();
    }
    return true;
  }

  function requestDeleteCsv(filename) {
    if (state.busy) return;
    if (!filename || !P.isValidCsvName(filename)) {
      U.toast("暂无可删除的 CSV 记录");
      return;
    }
    U.openModal("删除充电记录", "确认永久删除 " + filename + "？此操作不可撤销。", function () {
      B.enqueueMutation(async function () {
        U.setBusy(true);
        try {
          var res = await B.execAsync(B.sh("csv_delete '" + filename + "'"));
          var kv = P.parseKV(res.out);
          if (!P.isCmdOk(res, kv)) {
            U.toast(P.formatCmdError(res, kv, "删除记录失败", state.status));
            return;
          }
          var curSelected = state.selectedCsv || (state.csvDetail ? state.csvDetail.file : "");
          var isCurrent = (filename === curSelected) || !!(state.csvDetail && state.csvDetail.file === filename);
          state.lastCsvListKey = null;
          if (isCurrent) {
            closeCsvModal();
            closeCsvSheet();
            state.selectedCsv = "";
            resetCsvUiEmpty();
            updateCsvActionButtons(false);
            U.setText("csvSelectValue", "—");
            U.setText("csvSelectSummary", "暂无充电会话记录");
            await root.CVCHG.status.loadDiag(true);
          } else {
            var ok = await root.CVCHG.status.loadDiag(false);
            if (ok) {
              var nowSel = state.selectedCsv;
              if (!nowSel) {
                closeCsvModal();
                closeCsvSheet();
              } else if (nowSel !== curSelected) {
                await loadCsvData(nowSel);
              }
            }
          }
          U.toast("已删除记录: " + filename);
        } finally {
          U.setBusy(false);
        }
      });
    }, true);
  }

  function renderCsvChart(points) {
    var svg = $("csvSvg");
    if (!svg) return;
    if (!points.length) {
      svg.setAttribute("preserveAspectRatio", "xMidYMid meet");
      svg.innerHTML = '<text x="170" y="78" text-anchor="middle" fill="var(--coui-text-muted)" font-size="12">该会话暂无有效采样点</text>';
      return;
    }
    svg.setAttribute("preserveAspectRatio", "none");
    var W = 340, H = 150, padL = 8, padR = 8, padT = 10, padB = 14;
    var pwrs = [], vbats = [], temps = [];
    var rawMaxP = 0;
    for (var i = 0; i < points.length; i++) {
      var p = points[i].power;
      if (p > rawMaxP) rawMaxP = p;
      pwrs.push(p);
      vbats.push(points[i].vbat / 1000);
      temps.push(points[i].temp);
    }
    var maxP = Math.max(10, rawMaxP * 1.1);
    var minV = 3.2, maxV = 4.65;
    var minT = 20, maxT = 60;

    function mkLine(arr, lo, hi, color) {
      var pts = [];
      for (var j = 0; j < arr.length; j++) {
        var x = padL + (arr.length === 1 ? 0.5 : j / (arr.length - 1)) * (W - padL - padR);
        var ratio = (arr[j] - lo) / (hi - lo || 1);
        ratio = Math.max(0, Math.min(1, ratio));
        var y = H - padB - ratio * (H - padT - padB);
        pts.push(x.toFixed(1) + "," + y.toFixed(1));
      }
      return '<polyline points="' + pts.join(" ") + '" fill="none" stroke="' + color + '" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>';
    }

    svg.innerHTML =
      '<line x1="' + padL + '" y1="' + (H - padB) + '" x2="' + (W - padR) + '" y2="' + (H - padB) + '" stroke="var(--coui-divider)" stroke-width="1"/>' +
      mkLine(vbats, minV, maxV, "var(--coui-green)") +
      mkLine(temps, minT, maxT, "var(--coui-amber)") +
      mkLine(pwrs, 0, maxP, "var(--coui-primary)");
  }

  function bindCsvEvents() {
    U.onEl("csvOptions", "click", function (e) {
      var delBtn = e.target && e.target.closest ? e.target.closest(".csv-opt__del") : null;
      if (delBtn) {
        e.stopPropagation();
        requestDeleteCsv(delBtn.getAttribute("data-del"));
        return;
      }
      var optBtn = e.target && e.target.closest ? e.target.closest(".csv-opt") : null;
      if (optBtn) {
        var v = optBtn.getAttribute("data-v");
        state.selectedCsv = v || "";
        state.userPinnedHistoryCsv = !!(state.selectedCsv && state.selectedCsv !== state.lastTopCsv && state.selectedCsv !== state.lastActiveCsv);
        markCsvSelected();
        closeCsvSheet();
        loadCsvData(v);
      }
    });
    U.onEl("csvSelectTrigger", "click", openCsvSheet);
    U.onEl("csvSelectTrigger", "keydown", function (e) {
      if (e.key === "Enter" || e.key === " ") { e.preventDefault(); openCsvSheet(); }
    });
    U.onEl("csvSheet", "click", function (e) {
      if (e.target === $("csvSheet")) closeCsvSheet();
    });
    U.onEl("csvSheetCloseBtn", "click", closeCsvSheet);

    U.onEl("csvFilterToggle", "click", function () {
      state.filterEmptyCsv = !state.filterEmptyCsv;
      try { root.localStorage && root.localStorage.setItem("cvchg_filter_empty_csv", state.filterEmptyCsv ? "1" : "0"); } catch (e) {}
      var prevSel = state.selectedCsv;
      state.lastCsvListKey = null;
      var nextSel = renderCsvSelectFromLines(state.csvRawLines);
      state.userPinnedHistoryCsv = !!(nextSel && nextSel !== state.lastTopCsv && nextSel !== state.lastActiveCsv);
      if (nextSel && nextSel !== prevSel) {
        loadCsvData(nextSel);
      }
    });

    U.onEl("pruneEmptyCsvBtn", "click", function () {
      if (state.busy) return;
      var parsed = P.parseCsvListEntries(state.csvRawLines, state.filterEmptyCsv);
      var emptyItems = parsed.empty;
      if (!emptyItems.length) { U.toast("暂无 1 行空会话"); return; }
      U.openModal(
        "清理 1 行空会话",
        "将永久删除 " + emptyItems.length + " 份仅含 1 行的未接管记录（正在运行的当前会话会自动保留）。确认清理？",
        function () {
          B.enqueueMutation(async function () {
            U.setBusy(true);
            try {
              var deleted = 0, skipped = 0;
              var res = await B.execAsync(B.sh("csv_prune_empty"));
              var kv = P.parseKV(res.out);
              if (P.isCmdOk(res, kv)) {
                deleted = P.num(kv.DELETED, 0);
                skipped = P.num(kv.SKIPPED, 0);
              } else if (kv && kv.CODE === "unknown_cmd") {
                for (var i = 0; i < emptyItems.length; i++) {
                  var fn = emptyItems[i].name;
                  if (!P.isValidCsvName(fn)) continue;
                  var r2 = await B.execAsync(B.sh("csv_delete '" + fn + "'"));
                  var k2 = P.parseKV(r2.out);
                  if (P.isCmdOk(r2, k2)) deleted++;
                  else if (k2 && k2.CODE === "csv_in_use") skipped++;
                }
              } else {
                U.toast(P.formatCmdError(res, kv, "清理空会话失败", state.status));
                return;
              }
              state.lastCsvListKey = null;
              await root.CVCHG.status.loadDiag(true);
              if (deleted > 0) {
                U.toast("已清理 " + deleted + " 份空记录" + (skipped > 0 ? ("（跳过运行中 " + skipped + " 份）") : ""));
              } else if (skipped > 0) {
                U.toast("仅有的空记录正在使用中，已跳过");
              } else {
                U.toast("没有可清理的空记录");
              }
            } finally {
              U.setBusy(false);
            }
          });
        },
        true
      );
    });

    U.onEl("csvChartTrigger", "click", openCsvModal);
    U.onEl("csvChartTrigger", "keydown", function (e) {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        openCsvModal();
      }
    });
    U.onEl("csvModalClose", "click", closeCsvModal);
    U.onEl("csvModalDelete", "click", function () {
      var fn = state.csvDetail ? state.csvDetail.file : state.selectedCsv;
      requestDeleteCsv(fn);
    });
    U.onEl("deleteCsvBtn", "click", function () {
      requestDeleteCsv(state.selectedCsv);
    });
    U.onEl("csvModalBackdrop", "click", function (e) {
      if (e.target === $("csvModalBackdrop")) closeCsvModal();
    });

    var seriesBar = $("csvSeriesBar");
    var seriesBtns = seriesBar ? seriesBar.querySelectorAll(".series-chip") : [];
    for (var sbi = 0; sbi < seriesBtns.length; sbi++) {
      seriesBtns[sbi].addEventListener("click", function () {
        var sk = this.getAttribute("data-series");
        if (!sk) return;
        if (state.csvSeries[sk]) {
          var cnt = 0;
          for (var x = 0; x < C.CSV_SERIES_META.length; x++) {
            if (state.csvSeries[C.CSV_SERIES_META[x].key]) cnt++;
          }
          if (cnt <= 1) {
            U.toast("至少保留 1 条曲线");
            return;
          }
        }
        state.csvSeries[sk] = !state.csvSeries[sk];
        syncSeriesChipsUi();
        try { renderCsvDetailChart(); } catch (e2) { csvDetailPlot = null; }
        updateCsvScrubVisual();
      });
    }

    var dSvg = $("csvDetailSvg");
    function flushScrub() { scrubPending = false; scrubCsvAtClientX(scrubX); }
    if (dSvg) {
      dSvg.addEventListener("pointerdown", function (e) {
        state.csvScrubbing = true;
        if (csvDetailPlot) csvDetailPlot.rect = dSvgRect(dSvg);
        try { dSvg.setPointerCapture(e.pointerId); } catch (_err) {}
        scrubX = e.clientX;
        scrubPending = false;
        scrubCsvAtClientX(scrubX);
      });
      dSvg.addEventListener("pointermove", function (e) {
        if (!state.csvScrubbing) return;
        scrubX = e.clientX;
        if (scrubPending) return;
        scrubPending = true;
        requestAnimationFrame(flushScrub);
      });
      dSvg.addEventListener("pointerup", function () {
        state.csvScrubbing = false;
        if (scrubPending) flushScrub();
      });
      dSvg.addEventListener("pointercancel", function () { state.csvScrubbing = false; scrubPending = false; });
    }
    U.onEl("csvDetailReadout", "click", function () {
      if (state.csvScrubIdx !== null) {
        state.csvScrubIdx = null;
        updateCsvScrubVisual();
      }
    });

    U.onEl("exportCsvBtn", "click", async function () {
      if (state.busy) return;
      var bn = state.selectedCsv;
      if (!bn) { U.toast("暂无可导出的 CSV"); return; }
      if (!P.isValidCsvName(bn)) { U.toast("无效的记录文件名"); return; }
      U.setBusy(true);
      try {
        var res = await B.execAsync(B.sh("export csv '" + bn + "'"));
        var kv = P.parseKV(res.out);
        U.toast(P.isCmdOk(res, kv) ? ("已导出: " + kv.PATH) : P.formatCmdError(res, kv, "导出失败", state.status));
      } finally { U.setBusy(false); }
    });
  }

  root.CVCHG.csv = {
    resetCsvUiEmpty: resetCsvUiEmpty,
    updateCsvActionButtons: updateCsvActionButtons,
    syncCsvSheet: syncCsvSheet,
    markCsvSelected: markCsvSelected,
    openCsvSheet: openCsvSheet,
    closeCsvSheet: closeCsvSheet,
    renderCsvSelectFromLines: renderCsvSelectFromLines,
    openCsvModal: openCsvModal,
    closeCsvModal: closeCsvModal,
    syncLiveCsvBaseline: syncLiveCsvBaseline,
    maybeRefreshLiveCsv: maybeRefreshLiveCsv,
    loadCsvData: loadCsvData,
    requestDeleteCsv: requestDeleteCsv,
    renderCsvChart: renderCsvChart,
    bindCsvEvents: bindCsvEvents
  };
})(window);
