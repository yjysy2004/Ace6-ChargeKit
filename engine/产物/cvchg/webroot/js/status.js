/* cvchg WebUI 首页总览、通知栏、参数页状态徽标、诊断指标、节点表与运维动作 */
(function (root) {
  "use strict";

  var C = root.CVCHG.constants;
  var P = root.CVCHG.parsers;
  var state = root.CVCHG.state;
  var B = root.CVCHG.bridge;
  var U = root.CVCHG.ui;
  var $ = U.$;

  var polling = false;
  var statusGen = 0;
  var refreshing = false;
  var lastNoticeKey = null;
  var lastNodesKey = "";
  var nodeRowRefs = [];

  function updateProtoRowNodeState(pillId, enabled, disActive, disVal, isHt, replugPending, wiredOnline) {
    var el = $(pillId);
    if (!el) return;
    var forcedOff = (disActive === "1" && disVal === "1");
    el.className = "mini-tag";
    if (replugPending) {
      el.classList.add("amber");
      el.textContent = enabled ? "重插后启用" : "重插后禁用";
    } else if (!enabled && wiredOnline && !forcedOff) {
      el.classList.add("amber");
      el.textContent = "重插后禁用";
    } else if (forcedOff) {
      el.classList.add("amber");
      el.textContent = enabled ? "协议仍禁用(重插生效)" : "协议已禁用";
    } else if (!enabled && isHt) {
      el.classList.add("amber");
      el.textContent = "高温启用(延迟生效)";
    } else if (!enabled) {
      el.classList.add("gray");
      el.textContent = "等待同步";
    } else {
      el.classList.add("green");
      el.textContent = "协议已启用";
    }
  }

  function updateHookNodePill(pillId, cfgOn, kernelOn, hookLoaded, isHt) {
    var el = $(pillId);
    if (!el) return;
    el.className = "mini-tag";
    if (!hookLoaded) {
      el.classList.add("gray");
      el.textContent = "模块未加载";
    } else if (kernelOn) {
      if (cfgOn) {
        el.classList.add("green");
        el.textContent = "内核生效中";
      } else {
        el.classList.add("amber");
        el.textContent = "待释放关闭";
      }
    } else if (cfgOn && isHt) {
      el.classList.add("amber");
      el.textContent = "高温已暂关";
    } else {
      el.classList.add("gray");
      el.textContent = cfgOn ? "等待接管启用" : "未启用";
    }
  }

  function updateWarmNodePill(pillId, d, isHt) {
    var el = $(pillId);
    if (!el) return;
    var pol = P.getPolicy(d);
    var warmC = (pol.warmTarget / 10).toFixed(1);
    el.className = "mini-tag";
    if (!d || d.HOOK_LOADED !== "1") {
      el.classList.add("gray");
      el.textContent = "模块未加载";
      return;
    }
    var ws = P.parseWarmStat(d);
    var svs = P.parseSvoocStat(d);
    var anyOk = (ws.valid && (ws.uOk || ws.pOk)) || (svs.valid && svs.warmOk);
    var anyArmed = d.WARM_HOOK === "1" || d.SVOOC_WARM_HOOK === "1";
    var anyAct = (ws.uAct || ws.pAct) || (svs.warmAct || svs.vphyWarmAct);
    if (ws.valid && !anyOk) {
      el.classList.add("amber");
      el.textContent = "探针未注册";
    } else if (anyArmed) {
      el.classList.add("green");
      el.textContent = anyAct ? ("已升至 " + warmC + "°C") : "已开启待捕获";
    } else if (isHt) {
      el.classList.add("amber");
      el.textContent = "高温已恢复";
    } else {
      el.classList.add("gray");
      el.textContent = "待插电自动启用";
    }
  }

  function renderNotices(d) {
    var hasK = B.hasKsu();
    var isHt = d.CTL_PHASE === "high_temp" || d.HT_HOLD === "1";
    var isBypass = d.CTL_PHASE === "bypass" || d.PLC_BYPASS === "1";
    var key = [
      hasK ? 1 : 0,
      d.MOD_DISABLED || "",
      d.HOOK_LOADED || "",
      d.LADDER_HOOK || "",
      d.FULL_HOOK || "",
      d.WARM_HOOK || "",
      d.CFG_FULL_HOOK_ENABLE || "",
      d.CFG_LADDER_HOOK_ENABLE || "",
      d.CTL_PHASE || "",
      d.HT_HOLD || "",
      d.PLC_BYPASS || "",
      d.ZW_PID || "",
      d.CFG_UFCS_ENABLE || "",
      d.CFG_VOOC_ENABLE || "",
      d.CFG_PPS_ENABLE || "",
      d.CFG_SVOOC_CV_ENABLE || "",
      d.CAPS_AP_VOOCPHY || "",
      d.CAPS_ADSP_VOOC_ASSIST || "",
      d.WIRED_ONLINE || "",
      d.CHARGE_TYPE || "",
      d.CFG_THERMAL_TARGET || "",
      d.CFG_ENGAGE_MAX_TEMP || "",
      d.CFG_ENGAGE_RESUME_TEMP || "",
      d.CFG_FAILSAFE_RECOVER_MV || "",
      d.POLICY_WARM_TARGET || "",
      d.POLICY_ENGAGE_MAX_TEMP || "",
      d.POLICY_UFCS_LT_SVOOC || "",
      d.POLICY_UFCS_MAX_W || "",
      d.POLICY_SVOOC_MAX_W || ""
    ].join("|");
    if (key === lastNoticeKey) return;
    lastNoticeKey = key;

    var pol = P.getPolicy(d);
    var warmC = (pol.warmTarget / 10).toFixed(1);
    var host = $("notices");
    var tuningHost = $("tuningNotices");
    if (!host) return;
    var items = [];
    function pushNotice(kind, text) { items.push([kind, text]); }
    function mountNotices(target) {
      if (!target) return;
      var frag = document.createDocumentFragment();
      for (var ni = 0; ni < items.length; ni++) {
        frag.appendChild(U.createNoticeEl(items[ni][0], items[ni][1]));
      }
      target.replaceChildren(frag);
    }
    if (!hasK) {
      pushNotice("warn", "当前处于浏览器预览或非 KernelSU 环境，无法执行 root 读取与控制操作。");
      mountNotices(host);
      mountNotices(tuningHost);
      return;
    }
    if (d.MOD_DISABLED === "1") {
      pushNotice("warn", "模块在 KernelSU 中处于禁用状态。");
    }
    var fastProtoOn = d.CFG_UFCS_ENABLE === "1" || d.CFG_PPS_ENABLE === "1" || (d.CFG_VOOC_ENABLE === "1" && P.canUseSvoocAccel(d));
    if (!isHt && fastProtoOn) {
      if (d.HOOK_LOADED !== "1") {
        pushNotice("warn", "内核辅助模块未加载，WARM " + warmC + "°C 扩展/满充判定拦截/去阶梯接管均不可用。");
      } else if (d.CFG_FULL_HOOK_ENABLE !== "1") {
        pushNotice("warn", "满充判定拦截未开启（FULL_HOOK_ENABLE=0），UFCS/PPS/SVOOC 可能在原厂压限附近误判满充而掉回 5V。");
      }
    }
    if (isHt) {
      var effMax = Math.min(P.num(d.CFG_ENGAGE_MAX_TEMP, pol.engageMaxTemp), pol.engageMaxTemp);
      var effRes = Math.min(P.num(d.CFG_ENGAGE_RESUME_TEMP, effMax - 20), effMax - 10);
      var mxT = (effMax / 10).toFixed(1);
      var rsT = (effRes / 10).toFixed(1);
      pushNotice("warn", "当前已触发高温退回（≥" + mxT + "°C），强控节点已清零且关闭内核钩子，完全交还原厂；降温至 " + rsT + "°C 以下自动恢复。");
    }
    if (isBypass) {
      pushNotice("warn", "检测到系统旁路充电（PLC）已开启，强控节点与内核钩子已自动释放交还原厂；关闭旁路供电后自动恢复接管。");
    }
    if (d.CTL_PHASE === "low_temp") {
      pushNotice("warn", "当前电池温度过低（<15.0°C），模块已释放强控交还原厂保护，回温至 17.0°C 以上自动恢复接管。");
    }
    if (d.CTL_PHASE === "drop_latched") {
      pushNotice("warn", "本次充电会话连续掉 5V 达到重接管上限，已自动熔断交还原厂，物理拔线重插或冷却后恢复。");
    }
    if (d.CTL_PHASE === "failsafe") {
      var recMv = P.num(d.CFG_FAILSAFE_RECOVER_MV, 4200);
      pushNotice("danger", "已触发 FAILSAFE 过压锁存保护（CHG_DISABLE=1），需单芯电压回落至 " + recMv + "mV 以下或物理拔线恢复。");
    }
    if (d.CTL_PHASE === "failsafe_latched") {
      pushNotice("danger", "本次充电会话已连续触发过压熔断，模块已自动释放强控并交还原厂充电策略，物理拔线重插后恢复。");
    }
    if (pol.ufcsLtSvooc && d.CFG_VOOC_ENABLE === "0") {
      pushNotice("warn", "当前机型原厂 UFCS 最高仅约 " + pol.ufcsMaxW + "W（" + pol.capMax + "mA），低于 SVOOC 的 " + pol.svoocMaxW + "W；禁用 SVOOC 会导致原厂充电器降速，建议恢复开启 SVOOC 或使用第三方 PPS。");
    }
    var protoConflict = d.WIRED_ONLINE === "1" && (
      (d.CHARGE_TYPE === "15" && d.CFG_UFCS_ENABLE === "0") ||
      (d.CHARGE_TYPE === "14" && d.CFG_VOOC_ENABLE === "0") ||
      (d.CHARGE_TYPE === "8"  && d.CFG_PPS_ENABLE === "0")
    );
    if (protoConflict) {
      var curProtoName = P.liveProtoName(d);
      if (isHt) {
        pushNotice("warn", "当前协议与配置不一致，需重新拔插生效（当前 " + curProtoName + "；高温退回原厂期间配置将在降温恢复后生效）。");
      } else {
        pushNotice("warn", "当前协议与配置不一致，需重新拔插生效（当前仍为 " + curProtoName + "）。");
      }
    }
    mountNotices(host);
    mountNotices(tuningHost);
  }

  function renderOverviewStatus(d, ctx) {
    if (d.DEVICE_MODEL) U.setText("modelText", d.DEVICE_MODEL);
    U.setText("topBadge", d.MOD_VERSION ? ("cvchg " + d.MOD_VERSION) : "cvchg");

    var ph = C.PHASE_MAP[d.CTL_PHASE] || { text: d.CTL_PHASE || "未知", cls: "offline" };
    var circleCls = ph.cls === "ok" ? "ok"
      : (ph.cls === "warn" ? "warn"
        : (ph.cls === "danger" ? "err"
          : (ph.cls === "offline" ? "idle" : "blue")));
    if ($("heroCircle")) $("heroCircle").className = "status-circle " + circleCls;
    U.setText("phaseText", ph.text);

    renderNotices(d);

    var pol = P.getPolicy(d);
    var warmC = (pol.warmTarget / 10).toFixed(1);
    var cellSeries = P.num(d.CELL_SERIES, 2);
    if (cellSeries !== 1 && cellSeries !== 2) cellSeries = 2;
    var is1s = cellSeries === 1;
    U.setText("ibatLabel", is1s ? "电芯电流 (1S)" : "电池电流");
    U.setText("targetLabel", is1s ? "11V 总线目标 / Reset" : "目标电流 / Reset");
    U.setText("capLabel", is1s ? "11V 总线动态上限" : "动态电流上限");
    U.setText("thermalCeilLabel", is1s ? "11V 总线温控上限" : "温控电流上限");

    var rawIbat = P.num(d.IBAT_MA, 0);
    var packMw = P.num(d.PACK_MW, 0);
    var isDischarging = rawIbat > 0 && packMw > 0;
    var pwrW = (isDischarging && packMw >= 50 ? "-" : "") + (packMw / 1000).toFixed(1);
    U.setText("heroPower", pwrW);
    U.setText("heroKicker", d.WIRED_ONLINE === "1"
      ? (isDischarging ? (cellSeries + "S 实时包功率 · 净放电") : (cellSeries + "S 实时包功率"))
      : (isDischarging ? "未接入电源 · 电池待机放电" : "未接入电源 · 电池待机"));

    var protoName = P.liveProtoName(d);
    U.setText("protoChip", "协议 " + protoName);
    U.setText("uiSocVal", d.UI_SOC || "—");
    U.setText("realSocVal", d.BATT_SOC || "—");

    var hookText = "自动待机";
    if (!ctx.hookLoaded) {
      hookText = "未加载";
    } else if (ctx.isHt) {
      hookText = "高温退回";
    } else if (ctx.isBypass) {
      hookText = "旁路交还原厂";
    } else {
      var svsOv = P.parseSvoocStat(d);
      var totalFullBlk = P.parseFullStat(d).blocked + (svsOv.valid ? svsOv.fullBlocked : 0);
      var anyWarm = d.WARM_HOOK === "1" || d.SVOOC_WARM_HOOK === "1";
      var anyFull = d.FULL_HOOK === "1" || d.SVOOC_FULL_HOOK === "1";
      var activeHooks = [];
      if (anyWarm) activeHooks.push("WARM " + warmC + "°C");
      if (d.LADDER_HOOK === "2") activeHooks.push("阶梯全表");
      else if (d.LADDER_HOOK === "1") activeHooks.push("阶梯改写");
      if (P.num(d.SVOOC_IBUS_MA, 0) >= 300) activeHooks.push("SVOOC " + d.SVOOC_IBUS_MA + "mA");
      if (anyFull) activeHooks.push("满充拦截(" + totalFullBlk + ")");
      if (d.PDO_HOOK === "1") activeHooks.push("PDO 自愈");
      if (activeHooks.length > 0) {
        hookText = activeHooks.join(" · ");
      } else if (d.CFG_FULL_HOOK_ENABLE === "1" || d.CFG_LADDER_HOOK_ENABLE === "1") {
        hookText = "等待接管";
      }
    }
    U.setText("hookVal", hookText);

    U.setText("vbatVal", d.VBAT_MV || "—");
    U.setText("ibatVal", d.IBAT_MA || "—");
    var bt = (P.num(d.BATT_TEMP, 0) / 10).toFixed(1);
    var st = (P.num(d.SHELL_TEMP, 0) / 10).toFixed(1);
    U.setText("tempVal", bt + " / " + st);
    var adpW = (P.num(d.ADAPTER_POWER, 0) / 1000).toFixed(1);
    U.setText("vbusVal", d.VBUS_MV || "—");
    U.setText("vbusUnit", "mV · " + adpW + "W");

    var hasDynCeil = d.DYN_CEILING && P.num(d.DYN_CEILING, 0) > 0;
    var effCeil = hasDynCeil ? d.DYN_CEILING : "—";
    U.setText("capVal", d.DYN_CAP || "0");
    var trText = (d.TIMER_COUNT || "0") + "/" + P.valOr(d.CFG_TIMER_RESET_MAX, 8);
    U.setText("targetVal", d.LAST_TARGET_MA || "0");
    U.setText("targetUnit", "mA · TR " + trText);

    var effTgt = d.EFF_THERMAL_TARGET !== undefined && d.EFF_THERMAL_TARGET !== ""
      ? P.num(d.EFF_THERMAL_TARGET, P.num(d.CFG_THERMAL_TARGET, 450))
      : P.num(d.CFG_THERMAL_TARGET, 450);
    var nightBadge = d.NIGHT_ACTIVE === "1"
      ? "·夜"
      : (d.CFG_NIGHT_THERMAL_ENABLE === "1" ? "·日" : "");
    U.setText("thermalTargetVal", (effTgt / 10).toFixed(1) + nightBadge);
    U.setText("thermalCeil", effCeil);
    var thermalActive = hasDynCeil || d.CTL_PHASE === "engaged" || d.CTL_PHASE === "cv_only" || d.CTL_PHASE === "adsp_assist" || d.CTL_PHASE === "hard_red" || d.CTL_PHASE === "emerg";
    var hasThermalPred = d.THERMAL_PRED !== undefined && d.THERMAL_PRED !== "" && isFinite(Number(d.THERMAL_PRED)) && (thermalActive || P.num(d.THERMAL_PRED, 0) !== 0);
    U.setText("thermalPred", hasThermalPred ? (P.num(d.THERMAL_PRED, 0) / 10).toFixed(1) : "—");
    U.setText("effShutdownVal", P.formatEffShutdown(d));
    U.setText("origDdrcVal", P.formatOrigDdrc(d));
    U.setText("battCapVal", P.formatBattCapacity(d));
    U.setText("battCycleVal", P.formatBattCycle(d));

    U.setText("svcSummary",
      (ctx.svcUp ? "守护运行中" : "守护未运行") + " · " +
      (ctx.zwUp ? "控制器接管线程活跃" : (ctx.cwUp ? "Netlink 等待插电" : "控制器空闲")));

    var clearBtn = $("clearNodesBtn");
    var clearHint = $("clearNodesHint");
    if (clearBtn) {
      clearBtn.disabled = ctx.zwUp;
      clearBtn.title = ctx.zwUp ? "充电中请先停止接管" : "";
    }
    if (clearHint) clearHint.hidden = !ctx.zwUp;
  }

  function renderTuningPills(d, ctx) {
    var nightPill = $("nightThermalPill");
    if (nightPill) {
      if (d.NIGHT_ACTIVE === "1") {
        nightPill.className = "mini-tag blue";
        nightPill.textContent = "夜间生效中";
      } else if (d.CFG_NIGHT_THERMAL_ENABLE === "1") {
        nightPill.className = "mini-tag green";
        nightPill.textContent = "已启用 · 日间";
      } else {
        nightPill.className = "mini-tag gray";
        nightPill.textContent = "已关闭";
      }
    }
    var ufcsOn = d.CFG_UFCS_ENABLE === "1";
    var voocOn = d.CFG_VOOC_ENABLE === "1";
    var ppsOn  = d.CFG_PPS_ENABLE === "1";
    var shNodeOk = d.CAPS_SHELL_INJECT !== "0" && d.SHELL_INJECT_NODE_OK !== "0";
    if ($("shellInjectSwitch")) $("shellInjectSwitch").disabled = !shNodeOk;
    if ($("shellInjectPill")) {
      var shEl = $("shellInjectPill");
      var shInfo = P.describeShellInject(d, ctx);
      shEl.className = "mini-tag " + shInfo.cls;
      shEl.textContent = shInfo.text;
    }

    var bbOn = d.CFG_BYPASS_FORCE_BUCK === "1";
    var bbNodeOk = d.CAPS_PLC_BUCK !== "0" && d.PLC_FORCE_BUCK_NODE_OK !== "0";
    if ($("bypassBuckSwitch")) $("bypassBuckSwitch").disabled = !bbNodeOk;
    if ($("bypassBuckPill")) {
      var bbEl = $("bypassBuckPill");
      bbEl.className = "mini-tag";
      if (!bbNodeOk) {
        bbEl.classList.add("gray");
        bbEl.textContent = "节点不可用";
      } else if (d.PLC_FORCE_BUCK_ACTIVE === "1") {
        bbEl.classList.add("green");
        bbEl.textContent = ctx.isBypass ? "旁路 Buck 生效" : "内核已就绪";
      } else if (bbOn && ctx.isHt) {
        bbEl.classList.add("amber");
        bbEl.textContent = "高温已还原";
      } else if (bbOn) {
        bbEl.classList.add("gray");
        bbEl.textContent = "等待服务同步";
      } else {
        bbEl.classList.add("gray");
        bbEl.textContent = "未启用";
      }
    }

    var ufcsDisCap = d.CAPS_UFCS_DISABLE !== "0";
    var voocDisCap = d.CAPS_VOOC_DISABLE !== "0";
    var ppsDisCap  = d.CAPS_PPS_DISABLE  !== "0";
    var apVphyCap  = d.CAPS_AP_VOOCPHY === "1";
    var adspAssistCap = d.CAPS_ADSP_VOOC_ASSIST === "1";
    var svCvBypassed = d.CFG_SVOOC_CV_ENABLE === "0";
    if ($("ufcsSwitch")) $("ufcsSwitch").disabled = !ufcsDisCap;
    if ($("voocSwitch")) $("voocSwitch").disabled = !voocDisCap;
    if ($("ppsSwitch"))  $("ppsSwitch").disabled  = !ppsDisCap;
    U.setText("ufcsDesc", ufcsDisCap ? "控制 UFCS 协议开关（默认接管恒压与闭环温控）" : "当前设备缺少 UFCS_DISABLE 节点，由原厂托管");
    U.setText(
      "voocDesc",
      !voocDisCap
        ? "当前设备缺少 VOOC_DISABLE 节点，由原厂托管"
        : (svCvBypassed
            ? "已在配置中关闭 SVOOC 加速"
            : (apVphyCap
                ? "开启后自动启用 SVOOC 恒压加速与 49.5°C 温控"
                : (adspAssistCap
                    ? "开启后自动启用 SVOOC 闭环温控与 49.5°C 温区"
                    : "控制 SVOOC 协议开关")))
    );
    U.setText("ppsDesc", ppsDisCap ? "控制 PPS 协议开关（默认接管恒压与闭环温控）" : "当前设备缺少 PPS_DISABLE 节点，由原厂托管");
    U.setText("timerResetDesc", P.describeTimerReset(d));

    var wiredOnline = d.WIRED_ONLINE === "1";
    var replugMask = P.num(d.PROTO_REPLUG_MASK, 0);
    var ufcsConflict = wiredOnline && d.CHARGE_TYPE === "15" && !ufcsOn;
    var voocConflict = wiredOnline && d.CHARGE_TYPE === "14" && !voocOn;
    var ppsConflict  = wiredOnline && d.CHARGE_TYPE === "8"  && !ppsOn;
    function setProtoMissingPill(pillId) {
      var el = $(pillId);
      if (!el) return;
      el.className = "mini-tag gray";
      el.textContent = "无禁用节点(原厂托管)";
    }
    if (ufcsDisCap) {
      updateProtoRowNodeState("ufcsNodePill", ufcsOn, d.UFCS_DIS_ACTIVE, d.UFCS_DIS_VAL, ctx.isHt, ((replugMask & 1) !== 0) || ufcsConflict, wiredOnline);
    } else {
      setProtoMissingPill("ufcsNodePill");
    }
    if (voocDisCap) {
      updateProtoRowNodeState("voocNodePill", voocOn, d.VOOC_DIS_ACTIVE, d.VOOC_DIS_VAL, ctx.isHt, ((replugMask & 2) !== 0) || voocConflict, wiredOnline);
    } else {
      setProtoMissingPill("voocNodePill");
    }
    if (ppsDisCap) {
      updateProtoRowNodeState("ppsNodePill", ppsOn, d.PPS_DIS_ACTIVE, d.PPS_DIS_VAL, ctx.isHt, ((replugMask & 4) !== 0) || ppsConflict, wiredOnline);
    } else {
      setProtoMissingPill("ppsNodePill");
    }

    var pps55Unlockable = d.POLICY_PPS_55W_UNLOCKABLE === "1";
    var pps55Row = $("pps55wRow");
    var pps55Sep = $("pps55wSep");
    if (pps55Row) pps55Row.hidden = !pps55Unlockable;
    if (pps55Sep) pps55Sep.hidden = !pps55Unlockable;
    if (pps55Unlockable) {
      var p55CfgOn = d.CFG_PPS_55W_UNLOCK === "1";
      var p55Sw = $("pps55wSwitch");
      if (p55Sw) p55Sw.disabled = !ctx.hookLoaded && !p55CfgOn;
      var p55St = P.parsePpsUnlockStat(d);
      U.setText("pps55wDesc", "免刷 DTBO 解锁 55W PPS");
      var p55Pill = $("pps55wPill");
      if (p55Pill) {
        p55Pill.className = "mini-tag";
        if (!ctx.hookLoaded) {
          p55Pill.classList.add("amber");
          p55Pill.textContent = "内核未加载";
        } else if (p55St.valid && p55St.canary) {
          p55Pill.classList.add("red");
          p55Pill.textContent = "保护触发(回退33W)";
        } else if (p55St.valid && !p55St.scanOk) {
          p55Pill.classList.add("amber");
          p55Pill.textContent = "内核暂不兼容";
        } else if (p55St.valid && p55St.active) {
          p55Pill.classList.add("green");
          p55Pill.textContent = "已生效 " + (p55St.curMa / 1000).toFixed(1) + "A";
        } else if (p55CfgOn && ctx.isHt) {
          p55Pill.classList.add("amber");
          p55Pill.textContent = "高温已还原";
        } else if (p55CfgOn) {
          p55Pill.classList.add("blue");
          p55Pill.textContent = d.PPS_UNLOCK_55W === "1" ? "等待 PPS 触发" : "已开启待命";
        } else {
          p55Pill.classList.add("gray");
          p55Pill.textContent = "未启用";
        }
      }
    }

    var csPill = $("cellSeriesPill");
    if (csPill) {
      var effS = (d.CELL_SERIES === "1" || d.CELL_SERIES === "2") ? d.CELL_SERIES : "2";
      var cfgS = d.CFG_CELL_SERIES === "1" ? "手动 1S" : (d.CFG_CELL_SERIES === "2" ? "手动 2S" : "自动");
      csPill.className = "mini-tag " + (effS === "1" ? "blue" : "green");
      csPill.textContent = "生效 " + effS + "S · " + cfgS;
    }

    var uvInfo = P.getUvInfo(d);
    var uvDesc = P.describeUvStatus(d);
    if ($("uvUnlockSwitch")) $("uvUnlockSwitch").disabled = !uvInfo.supported;
    if ($("uvNoSuperPsSwitch")) $("uvNoSuperPsSwitch").disabled = !uvInfo.supported;
    if ($("uvStatusPill")) {
      $("uvStatusPill").className = "mini-tag " + uvDesc.cls;
      $("uvStatusPill").textContent = uvDesc.pill;
    }
    U.setText("uvUnlockDesc", uvDesc.desc);
    if ($("uvTargetSub")) {
      if (uvInfo.supported) {
        var origSub = uvInfo.origVbat0 > 0 ? (" · 原厂 " + uvInfo.origVbat0 + "mV") : "";
        $("uvTargetSub").textContent = "安全范围 " + uvInfo.minMv + "–" + uvInfo.maxMv + "mV · 建议下限 " + uvInfo.uvThr + "mV" + origSub;
      } else {
        $("uvTargetSub").textContent = uvInfo.conflict !== "none"
          ? ("已由独立模块 " + uvInfo.conflict + " 接管")
          : "当前设备不支持（已锁定）";
      }
    }
    if ($("uvPolicyPill")) {
      var pEl = $("uvPolicyPill");
      if (!uvInfo.supported) {
        pEl.className = "mini-tag gray";
        pEl.textContent = "不可用";
      } else if (uvInfo.policyApplied) {
        pEl.className = "mini-tag green";
        pEl.textContent = "已禁用 1% 省电";
      } else if (uvInfo.policyWarn) {
        pEl.className = "mini-tag amber";
        pEl.textContent = "策略未就绪";
      } else if (uvInfo.cfgEnable && uvInfo.cfgNoSuperPs) {
        pEl.className = "mini-tag blue";
        pEl.textContent = "待同步";
      } else {
        pEl.className = "mini-tag gray";
        pEl.textContent = "未启用";
      }
    }

    var cfgLadderOn = d.CFG_LADDER_HOOK_ENABLE === "1";
    var cfgFullOn   = d.CFG_FULL_HOOK_ENABLE === "1";
    if ($("ladderSwitch")) $("ladderSwitch").disabled = !ctx.hookLoaded;
    if ($("fullHookSwitch")) $("fullHookSwitch").disabled = !ctx.hookLoaded;
    if ($("ladderResetBtn")) $("ladderResetBtn").disabled = !ctx.hookLoaded;
    updateHookNodePill("ladderNodePill", cfgLadderOn, d.LADDER_HOOK === "1" || d.LADDER_HOOK === "2", ctx.hookLoaded, ctx.isHt);
    updateHookNodePill("fullHookNodePill", cfgFullOn, d.FULL_HOOK === "1" || d.SVOOC_FULL_HOOK === "1", ctx.hookLoaded, ctx.isHt);
    updateWarmNodePill("warmNodePill", d, ctx.isHt);
    U.setText("ladderResetHint", P.ladderStateText(d, false));
  }

  function renderDiagMetrics(d, ctx) {
    if ($("diagDeviceSub")) {
      var parts = [];
      if (d.KMI_KEY && d.KMI_KEY !== "unknown") parts.push(d.KMI_KEY);
      if (d.PROFILE_MATCH) parts.push(d.PROFILE_MATCH);
      if (d.CELL_SERIES === "1" || d.CELL_SERIES === "2") parts.push(d.CELL_SERIES + "S");
      $("diagDeviceSub").textContent = parts.length ? parts.join(" · ") : "机型拓扑、守护进程与保护状态";
    }

    var procMain = ctx.svcUp ? ("守护 #" + d.SVC_PID) : "守护未运行";
    var procSub = ctx.zwUp
      ? ("主控 run #" + d.ZW_PID)
      : (ctx.cwUp ? ("Netlink wait #" + d.CW_PID) : "主控空闲");
    U.renderKvTwoLine($("procState"), procMain, procSub);

    var apCap = d.CAPS_AP_VOOCPHY === "1";
    var adspCap = d.CAPS_ADSP_VOOC_ASSIST === "1";
    var svs = P.parseSvoocStat(d);
    var ph = C.PHASE_MAP[d.CTL_PHASE] || { text: d.CTL_PHASE || "未知", cls: "offline" };
    var archMain = apCap ? "AP VOOCPHY" : (adspCap ? "高通 ADSP" : "标准平台");
    var archSub = ph.text + (d.WIRED_ONLINE === "1" ? (" · " + P.liveProtoName(d)) : "");
    U.renderKvTwoLine($("archPhaseState"), archMain, archSub);

    var soh = String(d.BATT_SOH || "").trim();
    var hasRm = d.BATT_RM !== undefined && d.BATT_RM !== "" && isFinite(Number(d.BATT_RM)) && Number(d.BATT_RM) >= 0;
    var rm = hasRm ? Math.round(Number(d.BATT_RM)) : -1;
    var fcc = P.num(d.BATT_FCC, 0);
    var capText = fcc > 0 ? (rm >= 0 ? (rm + " / " + fcc + " mAh") : (fcc + " mAh")) : "";
    if (soh && soh !== "0") {
      U.renderKvTwoLine($("battSoh"), soh + "%", capText);
    } else {
      U.renderKvTwoLine($("battSoh"), capText || "—", "");
    }

    var dropCnt = P.num(d.DROP_COUNT, 0);
    var maxRe = P.num(d.CFG_MAX_REENGAGE, 3);
    var dropParts = [];
    if (svs.valid && svs.cpFault > 0) dropParts.push("CP 故障钳 " + (svs.cpFault * 100) + "mA");
    if (d.CTL_PHASE === "drop_latched") dropParts.push("已熔断（降温/5min 恢复）");
    else if (d.CTL_PHASE === "bus_drop") dropParts.push("掉 5V 释放中");
    else if (ctx.isHt) dropParts.push("高温交还原厂");
    else if (ctx.isBypass) dropParts.push("旁路供电让渡");
    else if (dropCnt > 0) dropParts.push("已触发重接管保护");
    else dropParts.push(ctx.zwUp ? "本次会话正常" : "待机");
    U.renderKvTwoLine($("dropState"), dropCnt + " / " + maxRe + " 次", dropParts.join(" · "));

    var pol = P.getPolicy(d);
    var warmC = (pol.warmTarget / 10).toFixed(1);
    var ws = P.parseWarmStat(d);
    var fs = P.parseFullStat(d);
    var pds = P.parsePdoStat(d);
    var tfg = P.parseTfgStat(d);

    if (!ctx.hookLoaded) {
      var noKoSub = adspCap ? "ADSP SVOOC 仍可用户态温控" : "需加载内核模块";
      U.renderKvTwoLine($("unstepState"), "模块未加载", noKoSub);
    } else {
      var pucParts = (d.PUC_STAT || "").split(/\s+/);
      var pucPoisoned = pucParts.length >= 8 && pucParts[3] === "1";
      var svIbus = P.num(d.SVOOC_IBUS_MA, 0);
      var svInit = P.num(d.SVOOC_INIT_CAP_MA, 0);
      var uMain;
      if (pucPoisoned) {
        uMain = "阶梯已停写 (需重置)";
      } else if (svIbus >= 300) {
        uMain = "SVOOC 接管 " + svIbus + "mA";
      } else if (d.LADDER_HOOK === "2") {
        uMain = "全表生效中 (UFCS PR)";
      } else if (d.LADDER_HOOK === "1") {
        uMain = "生效中 (UFCS/PPS)";
      } else if (d.CTL_PHASE === "adsp_assist") {
        uMain = "ADSP 温控协同中";
      } else if (ctx.isHt) {
        uMain = "高温已暂关";
      } else {
        uMain = "全协议就绪待命";
      }
      var uSubs = [];
      uSubs.push("阶梯改写 " + (d.PUC_PATCHED || "0") + (P.num(d.PUC_SKIPPED, 0) > 0 ? ("/跳" + d.PUC_SKIPPED) : ""));
      if (apCap) {
        var svDesc = svs.valid && !svs.currOk
          ? "SVOOC 探针未就绪"
          : ("SVOOC 调流 " + svs.currPatched +
            (svInit >= 300 ? (" · 首帧 " + svInit + "mA") : "") +
            (svs.pccBypass ? " · PCC" : ""));
        uSubs.push(svDesc);
      } else if (adspCap) {
        uSubs.push("SVOOC ADSP 温控(保留原厂阶梯)");
      }
      U.renderKvTwoLine($("unstepState"), uMain, uSubs.join(" · "));
    }

    var cfgFullOn = d.CFG_FULL_HOOK_ENABLE === "1";
    if (!ctx.hookLoaded) {
      U.renderKvTwoLine($("fullHookState"), "未加载", "");
    } else if (!fs.kprobeOk && (!apCap || !svs.fullOk)) {
      U.renderKvTwoLine($("fullHookState"), "探针未注册", "见 dmesg");
    } else {
      var fActive = d.FULL_HOOK === "1" || d.SVOOC_FULL_HOOK === "1";
      var fMain = fActive
        ? ("生效中 (" + (d.SVOOC_FULL_HOOK === "1" ? "SVOOC" : "UFCS/PPS") + ")")
        : (ctx.isHt ? "高温暂关" : (cfgFullOn ? "等待接管启用" : "未启用"));
      var svBlk = (apCap && svs.valid) ? svs.fullBlocked : 0;
      var totalBlk = fs.blocked + svBlk;
      var fSub = apCap && svs.valid && svs.fullOk
        ? ("共拦截 " + totalBlk + " 次 (UFCS/PPS " + fs.blocked + " · SVOOC " + svBlk + ")")
        : ("UFCS/PPS 已拦截 " + fs.blocked + " 次");
      U.renderKvTwoLine($("fullHookState"), fMain, fSub);
    }

    if (!ctx.hookLoaded) {
      U.renderKvTwoLine($("warmState"), "未加载", "");
    } else {
      var readyProtos = [];
      if (ws.uOk) readyProtos.push("UFCS");
      if (ws.pOk) readyProtos.push("PPS");
      if (svs.valid && svs.warmOk) readyProtos.push("SVOOC");
      if (!readyProtos.length) {
        U.renderKvTwoLine($("warmState"), "探针未注册", "见 dmesg");
      } else {
        var anyWarmArmed = d.WARM_HOOK === "1" || d.SVOOC_WARM_HOOK === "1";
        var actProtos = [];
        if (ws.uAct) actProtos.push("UFCS");
        if (ws.pAct) actProtos.push("PPS");
        if (svs.valid && (svs.warmAct || svs.vphyWarmAct)) {
          actProtos.push(svs.warmAct && svs.vphyWarmAct ? "SVOOC(双层)" : "SVOOC");
        }
        var effWarmC = (svs.valid && (svs.warmAct || svs.vphyWarmAct) && svs.warmTgt > 0)
          ? (svs.warmTgt / 10).toFixed(1)
          : warmC;
        var wMain = anyWarmArmed
          ? (actProtos.length ? ("生效中 (" + effWarmC + "°C)") : "已开启 · 等待触发")
          : (ctx.isHt ? "高温恢复原厂" : "待机 (原厂)");
        var origT = ws.uOrig || ws.pOrig || (svs.valid ? svs.warmOrig : 0);
        var wSubParts = [];
        wSubParts.push((actProtos.length ? actProtos.join("/") : readyProtos.join("/")) + (actProtos.length ? " 已抬升" : " 就绪"));
        if (origT > 0) wSubParts.push("原值 " + (origT / 10).toFixed(1) + "°C");
        if (ws.patched > 0) wSubParts.push("改写 " + ws.patched + " 次");
        U.renderKvTwoLine($("warmState"), wMain, wSubParts.join(" · "));
      }
    }

    if ($("pdoState")) {
      var isMtk = String(d.SOC_VENDOR || "").toLowerCase() === "mtk";
      if (!ctx.hookLoaded) {
        U.renderKvTwoLine($("pdoState"), "未加载", "");
      } else if (pds.valid && !pds.ok) {
        if (isMtk) {
          U.renderKvTwoLine($("pdoState"), "MTK 不适用", "非高通 ADSP");
        } else {
          U.renderKvTwoLine($("pdoState"), "探针未注册", "见 dmesg");
        }
      } else {
        var pMain = d.PDO_HOOK === "1" ? "生效中" : (ctx.isHt ? "高温暂关" : "等待 UFCS 接管");
        U.renderKvTwoLine($("pdoState"), pMain, "命中 " + pds.hits + " · 自愈 " + pds.recovered);
      }
    }

    if ($("guardState")) {
      var shInfo2 = P.describeShellInject(d, ctx);
      var tfgPart;
      var tfgDetail;
      if (!ctx.hookLoaded) {
        tfgPart = "T_FG 未加载";
        tfgDetail = "T_FG 需加载内核模块";
      } else if (!tfg.valid || !tfg.ok) {
        tfgPart = "T_FG 未注册";
        tfgDetail = "T_FG 探针未注册";
      } else if (tfg.seq === 0) {
        tfgPart = "T_FG 只读就绪";
        tfgDetail = "T_FG 全协议只读待采样 (80°C 原厂红线)";
      } else {
        var tfgC = (tfg.temp01 / 10).toFixed(1) + "°C";
        tfgPart = "T_FG " + tfgC;
        tfgDetail = tfg.temp01 >= 785
          ? "T_FG 硬底线保护中 (红线 80°C)"
          : (tfg.temp01 >= 720
            ? "T_FG 主动防断保护中 (红线 80°C)"
            : ("T_FG 采样 " + tfg.seq + " · 72–78.5°C 阶梯防断 (80°C 红线)"));
      }
      U.renderKvTwoLine($("guardState"), tfgPart + " · 壳温" + shInfo2.short, tfgDetail);
    }

    if ($("uvDiagState")) {
      var uvD = P.describeUvStatus(d);
      U.renderKvTwoLine($("uvDiagState"), uvD.diagMain, uvD.diagSub);
    }
  }

  function renderStatus(d) {
    d.CFG_UFCS_ENABLE = d.CFG_UFCS_ENABLE === "0" ? "0" : "1";
    d.CFG_VOOC_ENABLE = d.CFG_VOOC_ENABLE === "0" ? "0" : "1";
    d.CFG_PPS_ENABLE  = d.CFG_PPS_ENABLE  === "0" ? "0" : "1";
    d.CFG_PPS_55W_UNLOCK = d.CFG_PPS_55W_UNLOCK === "1" ? "1" : "0";
    d.CFG_SVOOC_CV_ENABLE    = d.CFG_SVOOC_CV_ENABLE    === "0" ? "0" : "1";
    d.CFG_TIMER_RESET_ENABLE = d.CFG_TIMER_RESET_ENABLE === "0" ? "0" : "1";
    d.CFG_FULL_HOOK_ENABLE   = d.CFG_FULL_HOOK_ENABLE   === "0" ? "0" : "1";
    d.CFG_LADDER_HOOK_ENABLE = d.CFG_LADDER_HOOK_ENABLE === "0" ? "0" : "1";
    d.CFG_SHELL_TEMP_INJECT  = d.CFG_SHELL_TEMP_INJECT  === "0" ? "0" : "1";
    d.CFG_BYPASS_FORCE_BUCK  = d.CFG_BYPASS_FORCE_BUCK  === "1" ? "1" : "0";
    d.CFG_NIGHT_THERMAL_ENABLE = d.CFG_NIGHT_THERMAL_ENABLE === "1" ? "1" : "0";
    d.CFG_UV_UNLOCK_ENABLE = d.CFG_UV_UNLOCK_ENABLE === "1" ? "1" : "0";
    d.CFG_UV_NO_SUPER_PS   = d.CFG_UV_NO_SUPER_PS   === "0" ? "0" : "1";
    if (d.CFG_CELL_SERIES !== "1" && d.CFG_CELL_SERIES !== "2") d.CFG_CELL_SERIES = "0";

    state.status = d;
    root.CVCHG.tuning.syncPolicyConstraints(d);
    var ctx = {
      isHt: d.CTL_PHASE === "high_temp" || d.HT_HOLD === "1",
      isBypass: d.CTL_PHASE === "bypass" || d.PLC_BYPASS === "1",
      hookLoaded: d.HOOK_LOADED === "1",
      svcUp: P.num(d.SVC_PID, 0) > 0,
      zwUp: P.num(d.ZW_PID, 0) > 0,
      cwUp: P.num(d.CW_PID, 0) > 0
    };

    renderOverviewStatus(d, ctx);
    renderTuningPills(d, ctx);
    renderDiagMetrics(d, ctx);

    if (state.tab === "overview" && !state.csvLoaded && !state.csvLoading) {
      root.CVCHG.csv.syncLiveCsvBaseline(d);
      triggerLoadDiag(true);
    } else {
      root.CVCHG.csv.maybeRefreshLiveCsv(d);
    }

    root.CVCHG.adv.syncAdvFromStatus(d);

    var activeEl = document.activeElement;
    var editingTuning = !!(activeEl && activeEl.tagName === "INPUT" && $("tab-tuning") && $("tab-tuning").contains(activeEl));
    if (!state.dirty && !editingTuning) {
      var cfgKey = P.tuningCfgSig(d);
      if (cfgKey !== state.lastTuningCfgKey || !state.formBaseline) {
        root.CVCHG.tuning.fillTuningForm(d);
        state.lastTuningCfgKey = cfgKey;
      }
    }
  }

  function renderNodesFromLines(lines) {
    var host = $("nodesList");
    if (!host) return;
    var mmiVal = null;
    var favs = [];
    var effMap = {};
    for (var i = 0; i < lines.length; i++) {
      var line = lines[i];
      if (line.indexOf("MMI=") === 0) {
        mmiVal = line.slice(4);
      } else if (line.indexOf("FAV=") === 0) {
        var p = line.slice(4).split("|");
        favs.push({ name: p[0], fa: p[1], fv: p[2] });
      } else if (line.indexOf("EFF=") === 0) {
        var ep = line.slice(4).split("|");
        effMap[ep[0]] = ep[1] || "NA";
      }
    }

    var rows = [];
    if (mmiVal !== null) {
      rows.push({ name: "mmi_charging_enable", forced: mmiVal === "0", prefix: "当前 ", bold: mmiVal, sub: "" });
    }
    for (var j = 0; j < favs.length; j++) {
      var n = favs[j];
      var eff = effMap[n.name] || "NA";
      rows.push({ name: n.name, forced: n.fa === "1", prefix: "force=", bold: n.fa + ":" + n.fv, sub: "eff=" + eff });
    }

    var subEl = $("nodesSubtitle");
    if (subEl && favs.length > 0) {
      subEl.textContent = favs.length + " 个核心强控节点实时状态";
    }

    if (!rows.length) {
      lastNodesKey = "";
      nodeRowRefs = [];
      var empty = document.createElement("div");
      empty.className = "vot-empty";
      empty.textContent = "未能读取节点信息";
      host.replaceChildren(empty);
      return;
    }

    var sigParts = [];
    for (var s = 0; s < rows.length; s++) {
      var r = rows[s];
      sigParts.push(r.name + "|" + (r.forced ? "1" : "0") + "|" + r.prefix + "|" + r.bold + "|" + r.sub);
    }
    var sig = sigParts.join(";;");
    if (sig === lastNodesKey && nodeRowRefs.length === rows.length) return;
    lastNodesKey = sig;

    if (nodeRowRefs.length !== rows.length) {
      nodeRowRefs = [];
      var frag = document.createDocumentFragment();
      for (var k = 0; k < rows.length; k++) {
        var row = document.createElement("div");
        row.className = "node-item";
        var head = document.createElement("div");
        head.className = "node-head";
        var left = document.createElement("div");
        left.className = "node-left";
        var nEl = document.createElement("span");
        nEl.className = "node-name";
        var fTag = document.createElement("span");
        fTag.className = "mini-tag blue";
        fTag.textContent = "强控";
        left.appendChild(nEl);
        left.appendChild(fTag);
        var mEl = document.createElement("span");
        mEl.className = "node-meta";
        var pNode = document.createTextNode("");
        var bEl = document.createElement("b");
        mEl.appendChild(pNode);
        mEl.appendChild(bEl);
        head.appendChild(left);
        head.appendChild(mEl);
        var subLine = document.createElement("div");
        subLine.className = "node-sub";
        row.appendChild(head);
        row.appendChild(subLine);
        frag.appendChild(row);
        nodeRowRefs.push({ row: row, nEl: nEl, fTag: fTag, pNode: pNode, bEl: bEl, subLine: subLine });
      }
      host.replaceChildren(frag);
    }

    for (var m = 0; m < rows.length; m++) {
      var item = rows[m];
      var ref = nodeRowRefs[m];
      ref.row.className = "node-item" + (item.forced ? " forced" : "");
      ref.nEl.textContent = item.name;
      ref.fTag.hidden = !item.forced;
      ref.pNode.nodeValue = item.prefix;
      ref.bEl.textContent = item.bold;
      ref.subLine.textContent = item.sub;
      ref.subLine.hidden = !item.sub;
    }
  }

  async function loadStatus(force) {
    if (state.csvScrubbing) return;
    if (polling && !force) return;
    polling = true;
    var myStatusGen = ++statusGen;
    var startMutGen = B.getMutationGen();
    try {
      var res = await B.execAsync(B.sh("status"));
      if (myStatusGen !== statusGen || startMutGen !== B.getMutationGen()) return;
      var kv = P.parseKV(res.out);
      if (P.isCmdOk(res, kv)) {
        renderStatus(kv);
      } else {
        if ($("heroCircle")) $("heroCircle").className = B.hasKsu() ? "status-circle err" : "status-circle warn";
        if ($("phaseText")) $("phaseText").textContent = B.hasKsu() ? "读取失败" : "预览模式";
        renderNotices({});
      }
    } finally {
      if (myStatusGen === statusGen) polling = false;
    }
  }

  async function loadDiag(includeCsvChart, preferLatest, opts) {
    opts = opts || {};
    var prevSel = state.selectedCsv;
    var res = await B.execAsync(B.sh("diag"));
    var kv = P.parseKV(res.out);
    if (!P.isCmdOk(res, kv)) {
      if (B.hasKsu()) U.toast(P.formatCmdError(res, kv, "加载诊断信息失败", state.status));
      return false;
    }
    var raw = String(res.out || "");
    var split = raw.split(/\r?\n---BEGIN---(?:\r?\n|$)/);
    var headLines = split[0].split(/\r?\n/);
    renderNodesFromLines(headLines);
    var firstCsv = root.CVCHG.csv.renderCsvSelectFromLines(headLines, !!preferLatest);
    state.rawLogs = split.length > 1 ? split.slice(1).join("\n---BEGIN---\n") : "(暂无日志)";
    root.CVCHG.adv.renderLogs();
    if (includeCsvChart) {
      var needChart = !opts.skipSameCsv || !state.csvLoaded || firstCsv !== prevSel;
      state.csvLoaded = true;
      if (firstCsv && needChart) {
        await root.CVCHG.csv.loadCsvData(firstCsv);
      }
    }
    return true;
  }

  function triggerLoadDiag(includeCsvChart, preferLatest, opts) {
    if (state.csvLoading) return;
    state.csvLoading = true;
    loadDiag(includeCsvChart, !!preferLatest, opts).then(function (ok) {
      if (ok && includeCsvChart) state.csvLoaded = true;
      state.csvLoading = false;
      if (ok && !state.reconLoaded && !root.CVCHG.adv.isReconLoading()) {
        setTimeout(function () { root.CVCHG.adv.loadRecon(false, true); }, 250);
      }
    }, function () {
      state.csvLoading = false;
    });
  }

  async function loadNodes() {
    var res = await B.execAsync(B.sh("nodes"));
    var kv = P.parseKV(res.out);
    if (!P.isCmdOk(res, kv)) {
      if (B.hasKsu()) U.toast(P.formatCmdError(res, kv, "读取节点失败", state.status));
      return false;
    }
    renderNodesFromLines(String(res.out || "").split(/\r?\n/));
    return true;
  }

  function bindOpsEvents() {
    U.onEl("refreshBtn", "click", async function () {
      if (state.busy || refreshing) return;
      refreshing = true;
      try {
        state.userPinnedHistoryCsv = false;
        var includeChart = state.tab === "overview" || state.tab === "diag";
        await Promise.all([
          loadStatus(true),
          loadDiag(includeChart, true)
        ]);
        if (state.tab === "overview") root.CVCHG.adv.maybeSyncAdvInfo(true);
        U.toast("已刷新");
      } finally {
        refreshing = false;
      }
    });

    U.onEl("restartSvcBtn", "click", function () {
      if (state.busy) return;
      U.openModal("重启控制服务", "将停止当前控制器并清理全部强控节点与内核钩子后重新拉起后台守护进程（cvchg service，已启动系统将立即重连监听）。是否继续？", function () {
        B.enqueueMutation(async function () {
          U.setBusy(true);
          B.bumpMutationGen();
          try {
            var res = await B.execAsync(B.sh("restart_service"));
            var kv = P.parseKV(res.out);
            if (!P.isCmdOk(res, kv)) {
              U.toast(P.formatCmdError(res, kv, "重启控制服务失败", state.status));
              return;
            }
            U.toast("服务已重启，正在重新接入监听");
            setTimeout(function () { loadStatus(true); }, 1500);
          } finally { U.setBusy(false); }
        });
      });
    });

    U.onEl("stopClearBtn", "click", function () {
      if (state.busy) return;
      U.openModal("停用并释放节点", "将停止所有后台服务、清零全部强控 votable 节点与内核钩子并恢复 mmi=1，立即退回原厂充电策略（不卸载模块）。", function () {
        B.enqueueMutation(async function () {
          U.setBusy(true);
          B.bumpMutationGen();
          try {
            var res = await B.execAsync(B.sh("stop_and_clear"));
            var kv = P.parseKV(res.out);
            if (!P.isCmdOk(res, kv)) {
              U.toast(P.formatCmdError(res, kv, "停用模块接管失败", state.status));
              await loadStatus(true);
              return;
            }
            U.toast("已停用模块接管并释放全部强控节点");
            await loadStatus(true);
          } finally { U.setBusy(false); }
        });
      }, true);
    });

    U.onEl("clearNodesBtn", "click", function () {
      if (state.busy) return;
      if (state.status && P.num(state.status.ZW_PID, 0) > 0) {
        U.toast("充电中请先停止接管");
        return;
      }
      U.openModal("清理充电控制状态", "会清除模块写入的充电控制状态并交还原厂（仅在未接管充电时可用），确定继续？", function () {
        B.enqueueMutation(async function () {
          U.setBusy(true);
          B.bumpMutationGen();
          try {
            var res = await B.execAsync(B.sh("clear_forces"));
            var kv = P.parseKV(res.out);
            U.toast(P.isCmdOk(res, kv) ? "已清理充电控制状态" : P.formatCmdError(res, kv, "清理失败", state.status));
          } finally {
            U.setBusy(false);
            await loadStatus(true);
          }
        });
      });
    });

    U.onEl("resetConfBtn", "click", function () {
      if (state.busy) return;
      U.openModal("恢复默认配置", "将把 cvchg.conf 重置为默认参数（日常温控 45.0°C、夜间温控关闭 + UFCS/VOOC/PPS 全开）。确认重置？", function () {
        B.enqueueMutation(async function () {
          U.setBusy(true);
          B.bumpMutationGen();
          try {
            var res = await B.execAsync(B.sh("reset_conf"));
            var kv = P.parseKV(res.out);
            if (!P.isCmdOk(res, kv)) {
              U.toast(P.formatCmdError(res, kv, "恢复默认配置失败", state.status));
              await loadStatus(true);
              return;
            }
            state.lastTuningCfgKey = null;
            root.CVCHG.tuning.setDirty(false);
            if (kv.DEFERRED_HIGH_TEMP === "1") {
              U.toast("已恢复默认配置；当前处于高温退回原厂状态，降温恢复后自动生效");
            } else if (kv.REPLUG_REQUIRED === "1") {
              U.toast("已恢复默认配置，请物理重新拔插充电器使其生效");
            } else {
              U.toast("已恢复默认配置");
            }
            await loadStatus(true);
          } finally { U.setBusy(false); }
        });
      }, true);
    });

    U.onEl("reloadNodesBtn", "click", async function () {
      if (await loadNodes()) U.toast("节点已刷新");
    });

    U.onEl("exportBundleBtn", "click", function () {
      if (state.busy) return;
      U.openModal(
        "导出脱敏诊断包",
        "将打包硬件侦察、节点状态、当前配置、运行日志、最近 3 份有效充电曲线及充电驱动内核日志片段至 /sdcard/Download/cvchg/，不含个人隐私信息。",
        function () {
          if (state.busy) return;
          U.setBusy(true);
          var extra = (state.selectedCsv && P.isValidCsvName(state.selectedCsv))
            ? (" '" + state.selectedCsv + "'")
            : "";
          B.execAsync(B.sh("export bundle" + extra)).then(function (res) {
            var kv = P.parseKV(res.out);
            if (P.isCmdOk(res, kv) && kv.PATH) {
              var kb = Math.max(1, Math.round((Number(kv.BYTES || 0)) / 1024));
              var files = kv.FILES || "?";
              U.toast("已导出诊断包 (" + files + " 项 / " + kb + " KB): " + kv.PATH);
            } else {
              U.toast(P.formatCmdError(res, kv, "导出诊断包失败", state.status));
            }
          }).finally(function () {
            U.setBusy(false);
          });
        },
        false
      );
    });
  }

  root.CVCHG.status = {
    renderNotices: renderNotices,
    renderOverviewStatus: renderOverviewStatus,
    renderTuningPills: renderTuningPills,
    renderDiagMetrics: renderDiagMetrics,
    renderStatus: renderStatus,
    renderNodesFromLines: renderNodesFromLines,
    loadStatus: loadStatus,
    loadDiag: loadDiag,
    triggerLoadDiag: triggerLoadDiag,
    loadNodes: loadNodes,
    bindOpsEvents: bindOpsEvents
  };
})(window);
