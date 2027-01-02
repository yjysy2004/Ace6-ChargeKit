// SPDX-License-Identifier: GPL-2.0-only
// Zero-dependency unit tests for WebUI pure modules (`js/constants.js` + `js/parsers.js`).
// Run via: `node --test src/webui_tests/*.test.js`

"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const path = require("node:path");

const WEBROOT_JS = path.resolve(__dirname, "../../产物/cvchg/webroot/js");
const C = require(path.join(WEBROOT_JS, "constants.js"));
const P = require(path.join(WEBROOT_JS, "parsers.js"));

test("parseKV and isCmdOk handle headers, body split, and malformed lines", () => {
  const raw = [
    "RESULT=ok",
    "PROTO=14",
    "invalid_key=ignored",
    "BADLINE",
    "---BEGIN---",
    "row1,a,b",
    "---BEGIN---",
    "row2,c,d"
  ].join("\n");
  const kv = P.parseKV(raw);
  assert.equal(kv.RESULT, "ok");
  assert.equal(kv.PROTO, "14");
  assert.equal(kv.invalid_key, undefined);
  assert.equal(kv._BODY, "row1,a,b\n---BEGIN---\nrow2,c,d");
  assert.equal(P.isCmdOk({ code: 0 }, kv), true);
  assert.equal(P.isCmdOk({ code: 1 }, kv), false);
});

test("isSafeDir and isValidCsvName reject traversal and malformed inputs", () => {
  assert.equal(P.isSafeDir("/data/adb/modules/cvchg"), true);
  assert.equal(P.isSafeDir("../etc"), false);
  assert.equal(P.isSafeDir("/data/../etc"), false);
  assert.equal(P.isSafeDir("/data/bad;cmd"), false);
  assert.equal(P.isValidCsvName("cvchg-run-1799999999.csv"), true);
  assert.equal(P.isValidCsvName("cvchg-run-1799999999.csv.gz"), true);
  assert.equal(P.isValidCsvName("../cvchg-run-1.csv"), false);
  assert.equal(P.isValidCsvName("cvchg-run-abc.csv"), false);
});

test("describeTimerReset covers all AP-VOOCPHY / ADSP / UFCS / VOOC_DISABLE capability combinations", () => {
  // AP-VOOCPHY + UFCS + VOOC_DISABLE
  assert.match(
    P.describeTimerReset({ CAPS_AP_VOOCPHY: "1", CAPS_UFCS: "1", CAPS_VOOC_DISABLE: "1" }),
    /本机 UFCS \/ AP-SVOOC 均支持/
  );
  // AP-VOOCPHY + UFCS without VOOC_DISABLE
  assert.match(
    P.describeTimerReset({ CAPS_AP_VOOCPHY: "1", CAPS_UFCS: "1", CAPS_VOOC_DISABLE: "0" }),
    /本机仅支持 UFCS/
  );
  // AP-VOOCPHY + VOOC_DISABLE without UFCS
  assert.match(
    P.describeTimerReset({ CAPS_AP_VOOCPHY: "1", CAPS_UFCS: "0", CAPS_VOOC_DISABLE: "1" }),
    /本机仅支持 AP-SVOOC/
  );
  // AP-VOOCPHY without UFCS and without VOOC_DISABLE
  assert.match(
    P.describeTimerReset({ CAPS_AP_VOOCPHY: "1", CAPS_UFCS: "0", CAPS_VOOC_DISABLE: "0" }),
    /暂不支持/
  );
  // Qualcomm ADSP (e.g. RMX3888 / PJZ110) with UFCS
  assert.match(
    P.describeTimerReset({ CAPS_ADSP_VOOC_ASSIST: "1", CAPS_UFCS: "1" }),
    /本机仅支持 UFCS/
  );
  // Qualcomm ADSP without UFCS
  assert.match(
    P.describeTimerReset({ CAPS_ADSP_VOOC_ASSIST: "1", CAPS_UFCS: "0" }),
    /本机暂不支持/
  );
  // Fallback (unknown/browser preview)
  assert.match(P.describeTimerReset({}), /仅支持 UFCS 与 AP-SVOOC/);
});

test("parseSvoocStat supports 13/16/18/19-column kernel layouts", () => {
  const s18 = P.parseSvoocStat({
    SVOOC_STAT: "1 1 1 12 30 0 8 2 1 1 435 495 500 1 1 1 80 1"
  });
  assert.equal(s18.valid, true);
  assert.equal(s18.currPatched, 8);
  assert.equal(s18.fullBlocked, 2);
  assert.equal(s18.pccBypass, true);
  assert.equal(s18.vphyWarmAct, true);
  assert.equal(s18.txbuffOk, true);
  assert.equal(s18.initOrig, 80);
  assert.equal(s18.initSent, true);

  const s19 = P.parseSvoocStat({
    SVOOC_STAT: "1 1 1 12 30 0 8 2 1 1 435 495 500 0 1 1 1 80 1"
  });
  assert.equal(s19.pccBypass, true);
  assert.equal(s19.initOrig, 80);

  const sBad = P.parseSvoocStat({ SVOOC_STAT: "1 0" });
  assert.equal(sBad.valid, false);
});

test("parseCsvPoints and friendlyNote handle stock_tail, ADSP_RELEASE, target_ma=0, and 1S/2S power", () => {
  const rows = [
    "1700000001.0,86,4400,5000,380,10000,14,9100,adsp_assist ceil=9100",
    "1700000002.0,86,4380,1400,375,5000,14,0,ADSP_RELEASE",
    "1700000012.0,100,4450,0,350,5000,4,0,stock_tail",
    "1700000000.0,init,,,,,,,start series=2S"
  ];
  const pts2s = P.parseCsvPoints(rows, 2, 2);
  assert.equal(pts2s.length, 3);
  assert.equal(pts2s[0].power, (2 * 4400 * 5000) / 1e6);
  assert.equal(pts2s[2].target, 0);
  assert.equal(pts2s[2].power, 0);

  const pts1s = P.parseCsvPoints(rows, 1, 2);
  assert.equal(pts1s[0].power, (1 * 4400 * 5000) / 1e6);

  assert.equal(P.friendlyNote("ADSP_RELEASE"), "ADSP 释放交还原厂");
  assert.equal(P.friendlyNote("TERMINATE_TAIL"), "满充收尾交还原厂");
  assert.equal(P.friendlyNote("PPS_MOS_WD"), "PPS 看门狗释放");
  assert.equal(P.friendlyNote("stock_tail"), "原厂收尾续录");
  assert.equal(P.friendlyNote("adsp_assist ceil=8500"), "ADSP 温控上限 8500 mA");
  assert.equal(P.friendlyNote("adj=1 err=15 int=10"), "升流调节 · 电压误差 15 mV");
  assert.equal(P.friendlyNote("adj=-1 err=-5 int=0"), "降流调节 · 电压误差 -5 mV");
  assert.equal(P.friendlyNote("adj=0 err=2 int=0"), "维持稳定 · 电压误差 2 mV");
  assert.equal(P.friendlyNote("adj=-2 err=15 int=10"), "每拍调整 -2% · 电压误差 15 mV");
  assert.equal(C.PHASE_MAP.cv_only.text, "恒压调节");

  // Dead backend config fields must not appear in frontend FORM_FIELDS or PID_KEYS
  const formKeys = new Set(C.FORM_FIELDS.map((f) => f[0]));
  for (const deadKey of ["KP", "KI", "KD", "RAMP_COARSE_BELOW_PCT", "VBAT_CV_ONLY"]) {
    assert.equal(formKeys.has(deadKey), false, "dead field must be removed from FORM_FIELDS: " + deadKey);
    assert.equal(Boolean(C.PID_KEYS[deadKey]), false, "dead field must be removed from PID_KEYS: " + deadKey);
  }

  // Log filters must capture CP_HEADROOM, HW_TRIP, and PPS_MOS_WD_GUARD
  const logSample = [
    "[12:00:00] TICK 1 phase=loop_enter",
    "[12:00:01] CP_HEADROOM vbus=9860 >= 9850",
    "[12:00:02] HW_TRIP spike=10500",
    "[12:00:03] PPS_MOS_WD_GUARD zero ibat 2600ms"
  ].join("\n");
  assert.equal(P.filterLogLines(logSample, "events").filtered.length, 3);
  assert.equal(P.filterLogLines(logSample, "warn").filtered.length, 3);
});

test("validateConfBeforeSave enforces cross-key safety invariants", () => {
  const pol = P.getPolicy({ POLICY_PPS_VALIDATE_MAX_MV: "4490", POLICY_ENGAGE_MAX_TEMP: "495" });
  const baseVals = {
    UFCS_ENABLE: 1,
    VOOC_ENABLE: 1,
    PPS_ENABLE: 1,
    NIGHT_THERMAL_ENABLE: 0,
    NIGHT_THERMAL_START: 2300,
    NIGHT_THERMAL_END: 700,
    ENGAGE_MAX_TEMP: 495,
    ENGAGE_RESUME_TEMP: 475,
    WARN_ZONE: 4500,
    STOP_ZONE: 4530,
    SETPOINT: 4560,
    VOLT_MAX: 4565,
    FV_TARGET: 4560,
    HARD_RED: 4570,
    FAILSAFE: 4575,
    FAILSAFE_RECOVER_MV: 4200,
    LADDER_HOOK_ENABLE: 1,
    PPS_SETPOINT: 4550
  };
  assert.equal(P.validateConfBeforeSave(baseVals, pol, {}), null);
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, UFCS_ENABLE: 0, VOOC_ENABLE: 0, PPS_ENABLE: 0 }, pol, {}),
    /至少保留一种快充协议/
  );
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, NIGHT_THERMAL_ENABLE: 1, NIGHT_THERMAL_START: 2300, NIGHT_THERMAL_END: 2300 }, pol, {}),
    /开始时间与结束时间不能相同/
  );
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, LADDER_HOOK_ENABLE: 0, PPS_SETPOINT: 4550 }, pol, {}),
    /4490mV/
  );
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, FAILSAFE_RECOVER_MV: 4510 }, pol, {}),
    /FAILSAFE_RECOVER_MV/
  );
  const pol485 = P.getPolicy({ POLICY_PPS_VALIDATE_MAX_MV: "4490", POLICY_ENGAGE_MAX_TEMP: "485" });
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, ENGAGE_MAX_TEMP: 485, THERMAL_TARGET: 490 }, pol485, {}),
    /48\.5°C/
  );
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, ENGAGE_MAX_TEMP: 485, NIGHT_THERMAL_TARGET: 490 }, pol485, {}),
    /48\.5°C/
  );
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, ENGAGE_MAX_TEMP: 485, FULL_HOOK_MAX_TEMP: 490 }, pol485, {}),
    /48\.5°C/
  );
});

test("adv formatting, HHMM helpers, CSV filtering, and protocol labels work cleanly", () => {
  assert.equal(P.fmtAdvAdapterLabel("svooc_100w"), "SVOOC (100w)");
  assert.equal(P.fmtAdvAdapterLabel("pps"), "PPS");
  assert.equal(P.fmtMwToW(100000), "100 W");
  assert.equal(P.fmtMwToW(33500), "33.5 W");
  assert.equal(P.formatHhmm(700, 700), "07:00");
  assert.equal(P.formatHhmm(2359, 2300), "23:59");
  assert.deepEqual(P.parseHhmmPair("07:30", 7, 0), [7, 30]);
  assert.equal(P.liveProtoName({ CHARGE_TYPE: "14", CAPS_AP_VOOCPHY: "1" }), "SVOOC (AP 加速)");
  assert.equal(P.liveProtoName({ CHARGE_TYPE: "14", CAPS_ADSP_VOOC_ASSIST: "1" }), "SVOOC (ADSP 温控)");
  assert.equal(P.liveProtoName({ CHARGE_TYPE: "13" }), "VOOC");

  const list = P.parseCsvListEntries(["CSV=cvchg-run-1.csv|1", "CSV=cvchg-run-2.csv|25"], true);
  assert.equal(list.all.length, 2);
  assert.equal(list.empty.length, 1);
  assert.equal(list.visible.length, 1);
  assert.equal(list.visible[0].name, "cvchg-run-2.csv");
  assert.equal(C.PROTO_MAP["15"], "UFCS");
});

test("Mode A1 getUvInfo and describeUvStatus cover unsupported, conflict, and active states", () => {
  // Unsupported (no ddrc_strategy table)
  const noDdrc = P.describeUvStatus({ UV_SUPPORTED: "0", UV_UNSUPPORTED_REASON: "no_ddrc_table" });
  assert.equal(noDdrc.cls, "gray");
  assert.equal(noDdrc.pill, "非硅碳不支持");
  assert.equal(noDdrc.diagMain, "非硅碳不支持");

  // Unsupported (missing GAUGE_SHUTDOWN_VOLTAGE)
  const noVot = P.describeUvStatus({ UV_SUPPORTED: "0", UV_UNSUPPORTED_REASON: "no_votable" });
  assert.equal(noVot.pill, "缺少控制节点");
  assert.equal(noVot.diagMain, "节点缺失");

  // Conflict overrides UV_SUPPORTED=1 and UV_ACTIVE=1 (fail-closed)
  const conflictStatus = { UV_SUPPORTED: "1", UV_CONFLICT: "uvctl", UV_ACTIVE: "1", UV_MIN_MV: "2500", UV_MAX_MV: "3100" };
  const conflictInfo = P.getUvInfo(conflictStatus);
  assert.equal(conflictInfo.supported, false);
  assert.equal(conflictInfo.active, false);
  assert.equal(conflictInfo.conflict, "uvctl");
  const conflictDesc = P.describeUvStatus(conflictStatus);
  assert.equal(conflictDesc.cls, "amber");
  assert.match(conflictDesc.pill, /uvctl/);
  assert.match(conflictDesc.diagMain, /uvctl/);

  // Supported inactive with origVbat0=0 falls back to freshV0
  const inactiveInfo = P.getUvInfo({
    UV_SUPPORTED: "1",
    UV_MIN_MV: "2500",
    UV_MAX_MV: "3150",
    UV_UV_THR_MV: "2800",
    UV_FRESH_V0_MV: "3000",
    UV_DEFAULT_TARGET_MV: "2800",
    UV_ORIG_VBAT0_MV: "0",
    UV_ACTIVE: "0",
    CFG_UV_UNLOCK_ENABLE: "0",
    CFG_UV_TARGET_MV: "0",
    CFG_UV_NO_SUPER_PS: "1"
  });
  assert.equal(inactiveInfo.supported, true);
  assert.equal(inactiveInfo.displayTarget, 2800);
  const inactiveDesc = P.describeUvStatus({
    UV_SUPPORTED: "1",
    UV_MIN_MV: "2500",
    UV_MAX_MV: "3150",
    UV_FRESH_V0_MV: "3000",
    UV_ORIG_VBAT0_MV: "0"
  });
  assert.equal(inactiveDesc.cls, "gray");
  assert.equal(inactiveDesc.pill, "原厂默认");

  // Supported pending sync
  const pendingDesc = P.describeUvStatus({
    UV_SUPPORTED: "1",
    UV_MIN_MV: "2500",
    UV_MAX_MV: "3150",
    UV_DEFAULT_TARGET_MV: "2800",
    UV_TARGET_EFF_MV: "2700",
    UV_ORIG_VBAT0_MV: "3020",
    UV_ACTIVE: "0",
    CFG_UV_UNLOCK_ENABLE: "1"
  });
  assert.equal(pendingDesc.cls, "blue");
  assert.equal(pendingDesc.pill, "待服务同步");
  assert.match(pendingDesc.diagSub, /2700mV/);

  // Supported active (with and without policy applied)
  const activeDesc = P.describeUvStatus({
    UV_SUPPORTED: "1",
    UV_MIN_MV: "2500",
    UV_MAX_MV: "3150",
    UV_EFF_SHUTDOWN_MV: "2700",
    UV_ORIG_VBAT0_MV: "3020",
    UV_ACTIVE: "1",
    UV_POLICY_APPLIED: "1",
    CFG_UV_UNLOCK_ENABLE: "1",
    CFG_UV_NO_SUPER_PS: "1"
  });
  assert.equal(activeDesc.cls, "green");
  assert.equal(activeDesc.pill, "已生效 2700mV");
  assert.match(activeDesc.diagSub, /已禁用/);

  const activePendingPol = P.describeUvStatus({
    UV_SUPPORTED: "1",
    UV_EFF_SHUTDOWN_MV: "2700",
    UV_ACTIVE: "1",
    UV_POLICY_APPLIED: "0",
    CFG_UV_NO_SUPER_PS: "1"
  });
  assert.match(activePendingPol.diagSub, /待同步/);

  const activeStockPol = P.describeUvStatus({
    UV_SUPPORTED: "1",
    UV_EFF_SHUTDOWN_MV: "2700",
    UV_ACTIVE: "1",
    UV_POLICY_APPLIED: "0",
    CFG_UV_NO_SUPER_PS: "0"
  });
  assert.match(activeStockPol.diagSub, /原厂$/);
});

test("Mode A1 validateConfBeforeSave, formatCmdError, and tuningCfgSig respect migration and safety bounds", () => {
  const pol = P.getPolicy({ POLICY_PPS_VALIDATE_MAX_MV: "4490", POLICY_ENGAGE_MAX_TEMP: "495" });
  const baseVals = {
    UFCS_ENABLE: 1,
    VOOC_ENABLE: 1,
    PPS_ENABLE: 1,
    NIGHT_THERMAL_ENABLE: 0,
    NIGHT_THERMAL_START: 2300,
    NIGHT_THERMAL_END: 700,
    ENGAGE_MAX_TEMP: 495,
    ENGAGE_RESUME_TEMP: 475,
    WARN_ZONE: 4500,
    STOP_ZONE: 4530,
    SETPOINT: 4560,
    VOLT_MAX: 4565,
    FV_TARGET: 4560,
    HARD_RED: 4570,
    FAILSAFE: 4575,
    FAILSAFE_RECOVER_MV: 4200,
    LADDER_HOOK_ENABLE: 1,
    PPS_SETPOINT: 4550,
    UV_UNLOCK_ENABLE: 1,
    UV_TARGET_MV: 2700,
    UV_NO_SUPER_PS: 1
  };
  const unsupportedUv = P.getUvInfo({ UV_SUPPORTED: "0", UV_UNSUPPORTED_REASON: "no_ddrc_table" });
  const conflictUv = P.getUvInfo({ UV_SUPPORTED: "1", UV_CONFLICT: "uv2800" });
  const readyUv = P.getUvInfo({ UV_SUPPORTED: "1", UV_MIN_MV: "2500", UV_MAX_MV: "3100" });

  // Migrated UV_UNLOCK_ENABLE=1 on unsupported device must NOT block saving unrelated keys
  assert.equal(P.validateConfBeforeSave(baseVals, pol, { touchedUv: false, uvInfo: unsupportedUv }), null);
  assert.equal(
    P.validateConfBeforeSave(baseVals, pol, { touchedUv: true, uvInfo: unsupportedUv }),
    C.ERR_MAP.uv_unsupported_device
  );
  assert.match(
    P.validateConfBeforeSave(baseVals, pol, { touchedUv: true, uvInfo: conflictUv }),
    /uv2800/
  );
  assert.match(
    P.validateConfBeforeSave({ ...baseVals, UV_TARGET_MV: 2450 }, pol, { touchedUv: true, uvInfo: readyUv }),
    /2500–3100mV/
  );
  assert.equal(
    P.validateConfBeforeSave({ ...baseVals, UV_TARGET_MV: 2700 }, pol, { touchedUv: true, uvInfo: readyUv }),
    null
  );

  // All 5 uv_* error codes map cleanly
  assert.equal(P.formatCmdError({ code: 1 }, { CODE: "uv_conflict_module" }, "fallback", {}), C.ERR_MAP.uv_conflict_module);
  assert.equal(P.formatCmdError({ code: 1 }, { CODE: "uv_unsupported_device" }, "fallback", {}), C.ERR_MAP.uv_unsupported_device);
  assert.equal(P.formatCmdError({ code: 1 }, { CODE: "uv_low_voltage" }, "fallback", {}), C.ERR_MAP.uv_low_voltage);
  assert.equal(P.formatCmdError({ code: 1 }, { CODE: "uv_voltage_unavailable" }, "fallback", {}), C.ERR_MAP.uv_voltage_unavailable);
  assert.equal(
    P.formatCmdError({ code: 1 }, { CODE: "uv_target_out_of_range" }, "fallback", { UV_SUPPORTED: "1", UV_MIN_MV: "2500", UV_MAX_MV: "3100" }),
    "目标关机电压需在本机安全范围 2500–3100mV 内"
  );
  assert.equal(
    P.formatCmdError({ code: 1 }, { CODE: "invalid_temp_bounds" }, "fallback", { POLICY_ENGAGE_MAX_TEMP: "485" }),
    "高温退回阈值无效：需满足 30°C ≤ 恢复 < 退回 ≤ 48.5°C"
  );
  assert.equal(
    P.formatCmdError({ code: 1 }, { CODE: "invalid_value", DETAIL: "THERMAL_TARGET" }, "fallback", { POLICY_ENGAGE_MAX_TEMP: "485" }),
    "目标平衡温度需在 30.0 – 48.5°C 范围内 (THERMAL_TARGET)"
  );
  assert.equal(
    P.formatCmdError({ code: 1 }, { CODE: "invalid_value", DETAIL: "NIGHT_THERMAL_TARGET" }, "fallback", { POLICY_ENGAGE_MAX_TEMP: "485" }),
    "夜间目标温度需在 30.0 – 48.5°C 范围内 (NIGHT_THERMAL_TARGET)"
  );
  assert.equal(
    P.formatCmdError({ code: 1 }, { CODE: "invalid_value", DETAIL: "FULL_HOOK_MAX_TEMP" }, "fallback", { POLICY_ENGAGE_MAX_TEMP: "485" }),
    "满充拦截温度需在 30.0 – 48.5°C 范围内 (FULL_HOOK_MAX_TEMP)"
  );
  assert.equal(
    P.formatCmdError({ code: 1 }, { CODE: "uv_target_out_of_range" }, "fallback", {}),
    C.ERR_MAP.uv_target_out_of_range
  );

  // tuningCfgSig reacts to UV capability/range/target updates
  const sigBase = P.tuningCfgSig({ UV_SUPPORTED: "0", UV_MIN_MV: "0", UV_MAX_MV: "0", CFG_UV_TARGET_MV: "0" });
  const sigReady = P.tuningCfgSig({ UV_SUPPORTED: "1", UV_MIN_MV: "2500", UV_MAX_MV: "3100", CFG_UV_TARGET_MV: "0" });
  const sigTarget = P.tuningCfgSig({ UV_SUPPORTED: "1", UV_MIN_MV: "2500", UV_MAX_MV: "3100", CFG_UV_TARGET_MV: "2700" });
  assert.notEqual(sigBase, sigReady);
  assert.notEqual(sigReady, sigTarget);
});

test("overview battery formatters (formatEffShutdown, formatOrigDdrc, formatBattCapacity, formatBattCycle)", () => {
  assert.equal(P.formatEffShutdown({ UV_SUPPORTED: "1", UV_ACTIVE: "1", UV_EFF_SHUTDOWN_MV: "2800" }), "2800 mV · 已解容");
  assert.equal(P.formatEffShutdown({ UV_SUPPORTED: "1", UV_ACTIVE: "0", UV_EFF_SHUTDOWN_MV: "3200" }), "3200 mV");
  assert.equal(P.formatEffShutdown({ UV_EFF_SHUTDOWN_MV: "0", UV_VBAT_UV_MV: "3100" }), "3100 mV");
  assert.equal(P.formatEffShutdown({}), "—");

  assert.equal(P.formatOrigDdrc({ UV_ORIG_VBAT0_MV: "3200", UV_ORIG_VBAT1_MV: "3250" }), "3200 / 3250 mV");
  assert.equal(P.formatOrigDdrc({ UV_FRESH_V0_MV: "3000", UV_FRESH_V1_MV: "3060" }), "3000 / 3060 mV");
  assert.equal(P.formatOrigDdrc({ UV_ORIG_VBAT0_MV: "3100", UV_ORIG_VBAT1_MV: "0" }), "3100 mV");
  assert.equal(P.formatOrigDdrc({}), "—");

  assert.equal(P.formatBattCapacity({ BATT_RM: "3800", BATT_REAL_FCC: "5940", BATT_FCC: "5800" }), "3800 / 5940 mAh");
  assert.equal(P.formatBattCapacity({ BATT_RM: "3800", BATT_FCC: "5800" }), "3800 / 5800 mAh");
  assert.equal(P.formatBattCapacity({ BATT_RM: "0", BATT_REAL_FCC: "5900" }), "0 / 5900 mAh");
  assert.equal(P.formatBattCapacity({}), "—");

  assert.equal(P.formatBattCycle({ BATT_CYCLE: "344", DEEP_DISCHG_COUNTS: "1758" }), "344 次 / 1758");
  assert.equal(P.formatBattCycle({ BATT_CYCLE: "120" }), "120 次 / —");
  assert.equal(P.formatBattCycle({ DEEP_DISCHG_COUNTS: "55" }), "— / 55");
  assert.equal(P.formatBattCycle({}), "—");
});
