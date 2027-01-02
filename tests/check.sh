#!/usr/bin/env bash
# Host-side checks (no device writes): shell syntax, profile parse, defaults.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MOD="$ROOT/src/module"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }

echo "== shell syntax =="
while IFS= read -r -d '' f; do
    sh -n "$f" || fail "syntax: $f"
done < <(find "$MOD" -name '*.sh' -type f -print0)
if command -v node >/dev/null 2>&1; then
    node --check "$MOD/webroot/app.js" || fail "webroot/app.js syntax"
else
    echo "SKIP: node not available; WebUI JS syntax not checked"
fi

echo "== module identity =="
grep -qx 'id=cvchg' "$MOD/module.prop" || fail "module id"
grep -qx 'name=Ace6 充电引擎（ChargeKit 完整版）' "$MOD/module.prop" || fail "module name"
grep -qx 'author=yjysy2004' "$MOD/module.prop" || fail "module author"
grep -qE '^version=v[0-9]+\.[0-9]+\.[0-9]+-ace6\.[0-9]+$' "$MOD/module.prop" || fail "module version"
grep -qE '^versionCode=[0-9]+$' "$MOD/module.prop" || fail "module versionCode"

echo "== rules / switches =="
python3 - "$MOD" <<'PY'
from pathlib import Path
import re, sys

mod = Path(sys.argv[1])
prof = (mod / "profiles/PLQ110.rule").read_text()
common = (mod / "profiles/common.rule").read_text()
cfg = (mod / "unthrottle/config.conf").read_text()
svc = (mod / "unthrottle/service.sh").read_text()
uc = (mod / "unthrottle/common.sh").read_text()
un = (mod / "unthrottle/uninstall.sh").read_text()
ui = (mod / "unthrottle/ui-config.sh").read_text()
app = (mod / "webroot/app.js").read_text()

def section(text, name):
    m = re.search(r"^\[" + re.escape(name) + r"\]\n(.*?)(?=^\[|\Z)", text, re.M | re.S)
    assert m, f"missing section {name}"
    return m.group(1)

assert "[chg_boost]" not in prof, "chg_boost must be removed"
assert "[hm_gki]" not in common, "hm_gki must be removed"
for bad in ("14600", "0x3584", "UFCS 150W", "13.7A"):
    assert bad not in prof, f"unexpected legacy value {bad}"

pdqc = section(prof, "pdqc_27w")
ufcs = section(prof, "ufcs120_pps65")
assert re.search(r"^\s*default\s+on\s*$", pdqc, re.M), "pdqc_27w default"
assert re.search(r"^\s*default\s+on\s*$", ufcs, re.M), "ufcs120_pps65 default"
assert "pd-iclmax-ma = <3000>" in pdqc
assert "qc-iclmax-ma = <3000>" in pdqc
assert "input-power-mw = <2500 2500 7500 10000 15000 27000 27000>" in pdqc
assert "protocol_list" not in pdqc, "pdqc_27w must not overlap protocol_list"
assert "curr_max_ma = <10950>" in ufcs
assert "input_curr_max_ma = <0x2ac6 0x00>" in ufcs
assert "ufcs_strategy_normal_current = <10950>" in ufcs
assert "ufcs_over_high_or_low_current = <10950>" in ufcs
assert "pps_strategy_normal_current = <10950>" in ufcs
assert "pps_over_high_or_low_current = <6500>" in ufcs, "PPS high/low temp fallback must stay 6500"
assert "pps_strategy_high_current = <6500 6500 6500 6500 6500 6500>" in ufcs, "PPS high-temp strategy caps must stay 6500"
assert "pps_ibat_over_third = <6500>" in ufcs and "pps_ibat_over_oplus = <6500>" in ufcs, "PPS IBAT protection must stay 6500"
assert "protocol_list = <0x04 0x78 0x03 0x78 0x02 0x78 0x01 0x1b 0x05 0x1b>" in ufcs, "PPS protocol tag 120W, UFCS/PD/QC unchanged"
assert "target_vbus" not in ufcs and "pps_max_volt" not in ufcs, "11V cap is factory DTSI/driver; do not invent/override"
assert "ufcs_full_" not in ufcs and "pps_full_" not in ufcs, "full voltage must stay stock"

assert "hm_gki" not in common
assert "default  off" in section(common, "rm_lcf")
assert "default  off" in section(common, "ddrc")
assert "default  off" in section(common, "lock_votes")

assert "ENABLE=1" in cfg
assert "SCREEN_RELAX=0" in cfg
assert "THERMAL_RELAX=0" in cfg
assert "STOP_HORAE=0" in cfg
assert "bl=999" not in svc, "temperature guard must not be disabled"
assert 'max_bl=${MAX_BATT_TEMP_LIMIT:-48}' in svc and 'max_ul=${MAX_USB_TEMP_LIMIT:-53}' in svc
assert 'bl=$max_bl; ul=$max_ul' in svc, "tr=0 should guard at MAX temps"
assert 'if [ "$tr" = "1" ]; then\n        apply COOL_DOWN' in svc, "COOL_DOWN only under THERMAL_RELAX=1"
assert 'acquire_lock' in svc and 'release_lock' in svc
assert 'retry_horae' in svc and 'horae 恢复重试成功' in svc and '已释放强制但 horae 尚未恢复' in svc
assert '所有权记录写入失败' in uc and '所有权记录更新失败' in uc and 'conflict_once' in uc
assert '所有权记录写入失败，立即撤销强制' in uc and '所有权记录更新失败，回滚强制值' in uc, "ownership write failure must roll back force"
assert 'load_config' in svc and '. "$CONF"' not in svc
assert 'temp_c' in svc and 'if [ "$bt" = "999" ]' in svc
assert 'set_voter' in svc and 'migrate_legacy' in svc and 'recover_horae' in svc
assert 'voters.conf' in uc and 'state_add' in uc and 'release_voter' in uc
assert 'for v in COOL_DOWN VOOC_CURR' not in un
assert '7500' in un and 'COOL_DOWN' in un
assert 'mv -f' in ui and 'trap' in ui
assert "BATT_TEMP_LIMIT ' + String(+b) + ' USB_TEMP_LIMIT" in app, "temperature save must be atomic in WebUI"
assert '电池温度' in app and '尾插温度' in app and '温控状态' in app and '充电泵' in app
assert 'PPS 状态' in app and 'PPS 请求' in app and 'APDO / 选择' in app and 'ppsDiag' in app
assert '电池功率（2S 估算）' in app and '电池组电压（2S，原始读数×2）' in app
assert 'dtbo-guard.sh pre-revert' in app and 'dtbo-guard.sh post-revert' in app and '还原校验失败' in app
assert 'ppschg_ing' in app and 'pps_log' in app
assert 'runReport' in app and 'unthrottle/action.sh' in app
assert 'usb_temp' in app and 'cp_vin' in app and 'cp_work_mode' in app
assert "SCREEN_RELAX: '0'" in app and "STOP_HORAE: '0'" in app
assert 'runPanel' in (mod / 'webroot/index.html').read_text()
guard = (mod / 'bin/dtbo-guard.sh').read_text()
assert 'pre-revert' in guard and 'post-revert' in guard and 'sha256sum -c' in guard and 'DTBO 状态' in guard
ui2 = (mod / 'unthrottle/ui-config.sh').read_text()
assert 'validate)' in ui2 and 'config_validate' in ui2
custom = (mod / "customize.sh").read_text()
topun = (mod / "uninstall.sh").read_text()
msvc = (mod / "service.sh").read_text()
assert 'unthrottle-config.conf' in custom and 'OLD_MODULE' in custom and 'unthrottle/state/.' in custom and 'MODPATH/unthrottle/.forced' in custom
assert '旧默认配置迁移' in custom and 'set SCREEN_RELAX 0 THERMAL_RELAX 0 STOP_HORAE 0' in custom
assert 'CFG_VER_WANT=2' in custom and 'unthrottle-config.version' in custom and 'config-migration.log' in custom and 'config.conf.default' in custom
assert 'backup.sha256' in custom and 'SHA256' in custom
assert '警告：旧版 voter 状态保留失败' in custom and '警告：unthrottle 配置备份到 /data/obk 失败' in custom
assert 'unthrottle-config.conf' in topun and 'rm -f /data/obk/service.log' in topun
assert '外部冲突记录' in (mod / 'unthrottle/action.sh').read_text() and 'PPS / APDO' in (mod / 'unthrottle/action.sh').read_text()
assert 'DTBO-UNINSTALL-REMINDER' in topun and '卸载模块不会自动还原' in topun
assert 'dtbo-guard.sh' in topun and 'status' in topun
assert 'ENV=mismatch' in msvc and '跳过本模块全部充电/dtbo 干预' in msvc
assert '无法读取 dtbo 段数' in msvc and '跳过模块服务，不继续使用旧 env.conf' in msvc
assert '内核已变化' not in msvc
assert "BATT_TEMP_LIMIT=45" in cfg
assert "USB_TEMP_LIMIT=50" in cfg
assert "MAX_BATT_TEMP_LIMIT=48" in cfg
assert "MAX_USB_TEMP_LIMIT=53" in cfg
assert "SCREEN_RELAX" in svc and "THERMAL_RELAX" in svc
assert "COOL_DOWN_VOTER" in svc
assert 'id="ut-list"' in (mod / "webroot/index.html").read_text()
assert 'ut-save' in (mod / "webroot/app.js").read_text()
assert 'SCREEN_RELAX' in (mod / "webroot/app.js").read_text()
# UI sync / safety assertions (v1.2.2)
css = (mod / "webroot/app.css").read_text()
html = (mod / "webroot/index.html").read_text()
assert 'clamp(' in css and 'focus-visible' in css and '.sw::before' in css
assert '-webkit-tap-highlight-color:transparent' in css
assert 'metrics-hint' in html and 'about-obk' in html and 'role="dialog"' in html
assert 'FEATURE_DESC' in app and 'FEATURE_CONFIRM' in app and 'cvDefDisplay' in app
assert 'dtbo-guard.sh refresh' in app and 'about-obk' in app
assert 'FEATURE_DESC' in app and 'sec.desc' in app
assert 'watchdog.sh' in (mod / "service.sh").read_text()
assert 'stop_service' in (mod / "unthrottle/uninstall.sh").read_text()
assert 'refresh)' in guard and 'manifest_binds' in guard and '*..*' in guard
assert 'dtbo-guard.sh" refresh' in custom
assert 'PENDING_N' in custom and '跳过写入（不重复刷分区）' in custom
assert 'unthrottle 退出 rc=' in (mod / "unthrottle/watchdog.sh").read_text()
# 双引擎与环境门禁（v1.3.0 草案）
envsh = (mod / "lib/env.sh").read_text()
for key in ("ENGINE=", "ENGINE_REASON=", "BL_STATE=", "VB_STATE=", "FLASH_LOCKED=",
            "JAILBREAK=", "CVCHG_STATE=", "KERNEL_ENGINE=", "DTBO_WRITE_ALLOWED=",
            "PROPS_SPOOFED=", "BL_SOURCE="):
    assert key in envsh, f"env.sh missing output key {key}"
for token in ("ACE6_CMDLINE_FILE", "ACE6_GETPROP", "ACE6_CVCHG_MODULE_DIR", "ACE6_CVCHG_SYSFS",
              "ro.boot.flash.locked", "ro.boot.verifiedbootstate", "ro.boot.vbmeta.device_state",
              "androidboot.flash.locked", "androidboot.verifiedbootstate",
              "oplusboot.verifiedbootstate", "androidboot.vbmeta.device_state"):
    assert token in envsh, f"env.sh missing {token}"
assert 'engine_select' in envsh and 'bl_detect' in envsh and 'cvchg_detect' in envsh and 'engine_env' in envsh
assert 'PROPS_SPOOFED=1' in envsh, "cmdline-authoritative unlock must flag spoofed props"
assert 'BL_SOURCE=cmdline' in envsh and 'BL_SOURCE=props' in envsh and 'BL_SOURCE=none' in envsh
assert 'cmdline' in envsh and 'oplusboot.verifiedbootstate' in envsh
assert 'jailbreak_mode' not in custom, "customize must not abort on jailbreak; engine gate handles it"
assert 'engine_select' in custom and 'engine.env' in custom and 'ENGINE" != "dtbo"' in custom
assert 'preserve_runtime_data' in custom and 'finish_install' in custom
assert 'migrate_legacy_defaults_once' in custom and '.ace6_ut_defaults_v1' in custom, "legacy default migration must be one-shot"
assert custom.count('preserve_runtime_data') >= 3, "preserve_runtime_data must stay in both install branches"
assert 'set SCREEN_RELAX 0 THERMAL_RELAX 0 STOP_HORAE 0' in custom
assert '请先安装 cvchg' in custom and 'coexist：安装时不写 dtbo' in custom and '开机服务会按配置写入全量静态规则' in custom
assert '检测到 KSU 越狱模式' not in custom and '检测到 KSU 越狱模式' not in msvc
assert '. "$MODDIR/lib/env.sh"' in msvc and 'engine_select' in msvc and 'engine.env' in msvc
assert 'ENGINE" != "dtbo"' in msvc and '不写 dtbo' in msvc and '内核引擎' in msvc and 'engine_reason_cn' in msvc
assert 'ROOTMOD/lib/env.sh' in svc and 'engine_select' in svc and '不写 voter' in svc and 'ENGINE" != "dtbo"' in svc
assert "$_ck_cv_mod/disable" in envsh and "$_ck_cv_mod/remove" in envsh, "cvchg disable/remove must not count as installed"
assert svc.count('engine_select') >= 2, "runtime must re-check engine in the main loop"
assert 'ACE6_ENGINE_RECHECK_SEC:-5' in svc and '引擎切换' in svc and 'release_all "引擎切换"' in svc
assert 'stop_cv_daemon_if_enabled' in svc and 'daemon stop' in svc
assert '已释放本 boot 遗留所有权' in svc, "gate exit must release same-boot owned forces"
assert 'BOOT_WAIT_MAX=60' in svc and '等待 sys.boot_completed 超时' in svc, "unthrottle boot wait must be bounded"
assert 'BOOT_WAIT_MAX=60' in msvc and '等待 sys.boot_completed 超时' in msvc, "service boot wait must be bounded"
eng = (mod / "bin/engine-status.sh").read_text()
assert '../lib/env.sh' in eng and 'engine_select' in eng and 'engine_env' in eng
# WebUI full write gate (v1.3.0)
assert 'bin/engine-status.sh' in app
assert 'engineAllowsWrite' in app and "e.ENGINE === 'dtbo'" in app and "e.DTBO_WRITE_ALLOWED === '1'" in app
assert 'id="engine-banner"' in html and 'id="engine-line"' in html and 'id="engine-recheck"' in html
assert '未检测到 cvchg，ChargeKit 不会写 dtbo，请先安装 cvchg（内核引擎）' in app
assert '充电控制由 cvchg 接管，ChargeKit 不写 dtbo/不启动 unthrottle' in app
assert '引擎状态读取失败' in app
assert 'loadEngine(true)' in app and 'applyEngineGate' in app and 'syncUtGateNote' in app
assert 'afterPaint' in app and 'bindSwipe' in app and 'touchstart' in app and 'touchend' in app
assert "loadEngine(false);" in app and 'SYS_TTL' in app and 'CVLOG_TTL' in app
assert '.engine-line' in css and '.engine-banner' in css and '.engine-gate-note' in css
assert "engineDenyWrite('功能切换')" in app and "engineDenyWrite('恒压参数保存')" in app
assert "engineDenyWrite('运行时解限')" in app and "engineDenyWrite('dtbo 写入')" in app
assert "refuseEngineAction('无法还原 dtbo', 'revert')" in app
assert '不写 dtbo（包括还原）' in app and '如需还原，请按文档/快速启动方式处理' in app
assert '不写 dtbo（包括「应用并重启」与「还原为原厂」）' in app
assert 'sw.dataset.locked' in app and "$$('#dtbo-list .sw').concat($$('#rt-list .sw'))" in app
assert 'revert.disabled = !engineAllowsRevert()' in app and 'cvSave.disabled = !allow' in app
assert 'function engineAllowsRevert' in app and "ENGINE_POLICY === 'kernel'" in app and 'ENGINE_POLICY' in app
assert 'id="cv-save"' in html and 'id="rt-list"' in html and 'id="dtbo-list"' in html
assert re.search(r'id="cv-save"[^>]*disabled', html) and re.search(r'id="revert"[^>]*disabled', html)
print("rule/switch assertions: ok")
PY

echo "== multi-environment detection =="
grep -q '^OP6113L1=PLQ110$' "$MOD/profiles/devices.map" || fail "OP6113L1 alias"
grep -q '^ktm=PLQ110$' "$MOD/profiles/devices.map" || fail "ktm alias"
grep -q '^PLQ110=PLQ110$' "$MOD/profiles/devices.map" || fail "PLQ110 mapping"
grep -q 'match_env' "$MOD/customize.sh" || fail "customize env detection"
grep -q 'env.conf' "$MOD/customize.sh" || fail "customize env.conf"
grep -q 'DTBO_ENV' "$MOD/customize.sh" || fail "customize dtbo env"
grep -q '环境刷新' "$MOD/service.sh" || fail "service env refresh"
grep -q '不支持的机型' "$MOD/customize.sh" || fail "customize model guard"
grep -q 'engine_select' "$MOD/lib/env.sh" || fail "env engine_select"
grep -q 'engine_env' "$MOD/lib/env.sh" || fail "env engine_env"
grep -q 'ACE6_CMDLINE_FILE' "$MOD/lib/env.sh" || fail "env cmdline override"
grep -q 'ACE6_CVCHG_MODULE_DIR' "$MOD/lib/env.sh" || fail "env cvchg module override"
grep -q 'ACE6_CVCHG_SYSFS' "$MOD/lib/env.sh" || fail "env cvchg sysfs override"
grep -q 'PROPS_SPOOFED' "$MOD/lib/env.sh" || fail "env PROPS_SPOOFED"
grep -q 'BL_SOURCE' "$MOD/lib/env.sh" || fail "env BL_SOURCE"
grep -q 'PROPS_SPOOFED' "$ROOT/tests/test-engine.sh" || fail "test-engine spoof case"
grep -q 'keymint' "$ROOT/tests/test-engine.sh" || fail "test-engine keymint case"
grep -q 'engine_select' "$MOD/customize.sh" || fail "customize engine gate"
grep -q 'ENGINE" != "dtbo"' "$MOD/customize.sh" || fail "customize engine branch"
grep -q 'engine.env' "$MOD/customize.sh" || fail "customize engine.env"
grep -q '请先安装 cvchg' "$MOD/customize.sh" || fail "customize cvchg hint"
grep -q '安装时不写 dtbo' "$MOD/customize.sh" || fail "customize no-dtbo notice"
grep -q '开机服务会按配置写入全量静态规则' "$MOD/customize.sh" || fail "customize coexist notice"
! grep -q '检测到 KSU 越狱模式' "$MOD/customize.sh" || fail "customize must not abort on jailbreak"
grep -q 'engine_select' "$MOD/service.sh" || fail "service engine gate"
grep -q 'engine.env' "$MOD/service.sh" || fail "service engine.env"
grep -q '不写 dtbo' "$MOD/service.sh" || fail "service no-dtbo log"
grep -q '内核引擎' "$MOD/service.sh" || fail "service kernel-engine log"
! grep -q '检测到 KSU 越狱模式' "$MOD/service.sh" || fail "service must use engine gate, not early jailbreak exit"
grep -q 'engine_select' "$MOD/unthrottle/service.sh" || fail "unthrottle engine gate"
grep -q '不写 voter' "$MOD/unthrottle/service.sh" || fail "unthrottle no-voter log"
[ -f "$MOD/bin/engine-status.sh" ] || fail "engine-status.sh missing"
grep -q 'engine_env' "$MOD/bin/engine-status.sh" || fail "engine-status uses engine_env"
grep -q 'bin/engine-status.sh' "$ROOT/build.sh" || fail "build chmod engine-status.sh"
[ -f "$ROOT/tests/test-engine.sh" ] || fail "tests/test-engine.sh missing"
sh -c '
    . "$1/lib/env.sh"
    [ "$(rule_for_model PLQ110 "$2")" = PLQ110 ] || exit 1
    [ "$(rule_for_model OP6113L1 "$2")" = PLQ110 ] || exit 1
    [ -z "$(rule_for_model PJZ110 "$2")" ] || exit 1
    KSU_LATE_LOAD=1 jailbreak_mode || exit 1
    KSU_LATE_LOAD=0 jailbreak_mode && exit 1
    KSU_RUNTIME_MODE=late-load jailbreak_mode || exit 1
    KSU_RUNTIME_MODE=normal jailbreak_mode && exit 1
    exit 0
' sh "$MOD" "$MOD/profiles/devices.map" || fail "model/jailbreak guard"
sh -c '
    . "$1/lib/env.sh"
    [ "$(match_env "$(kernel_env 6.6.118-android15-8 0)" "$(dtbo_env 10)")" = stock ] || exit 1
    [ "$(match_env "$(kernel_env 6.6.118-android15-8-ace6-r2-daily-root-4k)" "$(dtbo_env 10)")" = r2 ] || exit 1
    [ "$(match_env "$(kernel_env 6.6.118-android15-8-ge10635625ae9-abogki577807702-4k 1)" "$(dtbo_env 10)")" = r2 ] || exit 1
    [ "$(match_env "$(kernel_env 6.6.142-android15-8-4k-uwu 0)" "$(dtbo_env 12)")" = uwu ] || exit 1
    [ "$(match_env "$(kernel_env 6.6.118-android15-8-ace6-r2-daily-root-4k 0)" "$(dtbo_env 12)")" = mismatch ] || exit 1
    [ "$(match_env "$(kernel_env 6.6.142-android15-8-4k-uwu 0)" "$(dtbo_env 10)")" = mismatch ] || exit 1
' sh "$MOD" || fail "environment matrix"

echo "== unthrottle config helper =="
UT="$TMP/ut"
mkdir -p "$UT"
cp "$MOD/unthrottle/ui-config.sh" "$MOD/unthrottle/common.sh" "$MOD/unthrottle/config.conf" "$UT/"
sh "$UT/ui-config.sh" validate >/dev/null || fail "ui-config validate"
sh "$UT/ui-config.sh" get > "$TMP/ut.out" || fail "ui-config get"
grep -qx 'SCREEN_RELAX=0' "$TMP/ut.out" || fail "ui-config get"
sh "$UT/ui-config.sh" set SCREEN_RELAX 1 >/dev/null || fail "ui-config set toggle"
grep -qx 'SCREEN_RELAX=1' "$UT/config.conf" || fail "ui-config persisted toggle"
sh "$UT/ui-config.sh" set BATT_TEMP_LIMIT 49 >/dev/null 2>&1 && fail "ui-config range upper"
sh "$UT/ui-config.sh" set BATT_TEMP_LIMIT 47 >/dev/null || fail "ui-config temp"
grep -qx 'BATT_TEMP_LIMIT=47' "$UT/config.conf" || fail "ui-config persisted temp"

echo "== one-time legacy defaults migration =="
# 从 customize.sh 提取 migrate_legacy_defaults_once()，在临时安装环境里执行：
# 标记不存在且配置为旧默认 1/0/1 -> 迁移一次并写标记；标记存在 -> 不再重置；
# 配置非旧默认 -> 只写标记不迁移；迁移失败 -> 不写标记，恢复后可重试。
MIG="$TMP/mig"
mkdir -p "$MIG/data" "$MIG/unthrottle"
cp "$MOD/unthrottle/ui-config.sh" "$MOD/unthrottle/common.sh" "$MOD/unthrottle/config.conf" "$MIG/unthrottle/"
sed -n '/^migrate_legacy_defaults_once() {$/,/^}$/p' "$MOD/customize.sh" > "$TMP/migrate.fn"
[ -s "$TMP/migrate.fn" ] || fail "migrate_legacy_defaults_once() not found in customize.sh"
grep -q '\.ace6_ut_defaults_v1' "$TMP/migrate.fn" || fail "migration marker missing from function"
mig_reset() {
    cp "$MOD/unthrottle/config.conf" "$MIG/unthrottle/config.conf"
    rm -f "$MIG/data/.ace6_ut_defaults_v1" "$MIG/out.log"
}
mig_old_defaults() {
    sed -i 's/^SCREEN_RELAX=.*/SCREEN_RELAX=1/; s/^THERMAL_RELAX=.*/THERMAL_RELAX=0/; s/^STOP_HORAE=.*/STOP_HORAE=1/' "$MIG/unthrottle/config.conf"
}
mig() {
    ( MODPATH="$MIG"; DATA="$MIG/data"
      . "$TMP/migrate.fn"
      ui_print() { printf '%s\n' "$*" >> "$MIG/out.log"; }
      migrate_legacy_defaults_once )
}
# A: marker absent + old default 1/0/1 -> migrate once, write marker
mig_reset
mig_old_defaults
mig || fail "migration A rc"
grep -qx 'SCREEN_RELAX=0' "$MIG/unthrottle/config.conf" || fail "migration A SCREEN_RELAX"
grep -qx 'THERMAL_RELAX=0' "$MIG/unthrottle/config.conf" || fail "migration A THERMAL_RELAX"
grep -qx 'STOP_HORAE=0' "$MIG/unthrottle/config.conf" || fail "migration A STOP_HORAE"
[ -f "$MIG/data/.ace6_ut_defaults_v1" ] || fail "migration A marker missing"
grep -q '旧默认配置迁移' "$MIG/out.log" || fail "migration A log missing"
# B: marker exists + user re-sets 1/0/1 -> must NOT be reset on later installs
mig_old_defaults
rm -f "$MIG/out.log"
mig || fail "migration B rc"
grep -qx 'SCREEN_RELAX=1' "$MIG/unthrottle/config.conf" || fail "marker present but SCREEN_RELAX reset"
grep -qx 'THERMAL_RELAX=0' "$MIG/unthrottle/config.conf" || fail "marker present but THERMAL_RELAX changed"
grep -qx 'STOP_HORAE=1' "$MIG/unthrottle/config.conf" || fail "marker present but STOP_HORAE reset"
[ -f "$MIG/out.log" ] && fail "migration ran again despite marker"
# C: marker absent + config not old default -> marker written, config untouched
mig_reset
mig || fail "migration C rc"
[ -f "$MIG/data/.ace6_ut_defaults_v1" ] || fail "migration C marker not written"
grep -qx 'SCREEN_RELAX=0' "$MIG/unthrottle/config.conf" || fail "migration C changed non-legacy config"
grep -qx 'THERMAL_RELAX=0' "$MIG/unthrottle/config.conf" || fail "migration C changed non-legacy config"
grep -qx 'STOP_HORAE=0' "$MIG/unthrottle/config.conf" || fail "migration C changed non-legacy config"
[ -s "$MIG/out.log" ] && fail "migration C printed migration message for non-legacy config"
# D: migration failure -> no marker, config kept, next run retries and succeeds
mig_reset
mig_old_defaults
mv "$MIG/unthrottle/ui-config.sh" "$MIG/unthrottle/ui-config.sh.real"
printf '#!/bin/sh\nexit 1\n' > "$MIG/unthrottle/ui-config.sh"
mig || fail "migration D rc"
[ -f "$MIG/data/.ace6_ut_defaults_v1" ] && fail "failed migration must not write marker"
grep -qx 'SCREEN_RELAX=1' "$MIG/unthrottle/config.conf" || fail "failed migration changed config"
grep -q '旧默认配置迁移失败' "$MIG/out.log" || fail "failed migration warning missing"
mv -f "$MIG/unthrottle/ui-config.sh.real" "$MIG/unthrottle/ui-config.sh"
rm -f "$MIG/out.log"
mig || fail "migration D retry rc"
[ -f "$MIG/data/.ace6_ut_defaults_v1" ] || fail "migration retry marker missing"
grep -qx 'SCREEN_RELAX=0' "$MIG/unthrottle/config.conf" || fail "migration retry did not migrate"
# E: marker write failure -> migration happened, warning printed, next install writes marker
mig_reset
mig_old_defaults
( MODPATH="$MIG"; DATA="$MIG/no-such-data-dir"
  . "$TMP/migrate.fn"
  ui_print() { printf '%s\n' "$*" >> "$MIG/out.log"; }
  migrate_legacy_defaults_once ) 2>/dev/null || fail "migration E rc"
grep -qx 'SCREEN_RELAX=0' "$MIG/unthrottle/config.conf" || fail "migration E did not migrate config"
[ -f "$MIG/no-such-data-dir/.ace6_ut_defaults_v1" ] && fail "marker written into missing DATA dir"
grep -q '旧默认迁移标记写入失败' "$MIG/out.log" || fail "marker write failure warning missing"
rm -f "$MIG/out.log"
mig || fail "migration E follow-up rc"
[ -f "$MIG/data/.ace6_ut_defaults_v1" ] || fail "follow-up install did not write marker"
grep -qx 'SCREEN_RELAX=0' "$MIG/unthrottle/config.conf" || fail "follow-up install reset config again"
echo "one-time legacy defaults migration: ok"

echo "== obk profile parse =="
cp "$MOD/bin/obk" "$TMP/obk"
chmod 0755 "$TMP/obk"
if [ "$(uname -m)" = "aarch64" ]; then
    OBK=("$TMP/obk")
elif command -v qemu-aarch64-static >/dev/null 2>&1; then
    OBK=(qemu-aarch64-static "$TMP/obk")
elif command -v qemu-aarch64 >/dev/null 2>&1; then
    OBK=(qemu-aarch64 "$TMP/obk")
else
    echo "SKIP: no aarch64 runner/qemu; profile parse skipped"
    OBK=()
fi
if [ "${#OBK[@]}" -gt 0 ]; then
    set +e
    "${OBK[@]}" --profiles "$MOD/profiles" --root "$TMP/root" --device OP6113L1 \
        --json prof list > "$TMP/prof.json" 2> "$TMP/obk.err"
    rc=$?
    set -e
    echo "obk rc=$rc"
    grep -q '"id":"pdqc_27w"' "$TMP/prof.json" || { cat "$TMP/prof.json" "$TMP/obk.err"; fail "pdqc_27w not parsed"; }
    grep -q '"id":"ufcs120_pps65"' "$TMP/prof.json" || { cat "$TMP/prof.json" "$TMP/obk.err"; fail "ufcs120_pps65 not parsed"; }
    grep -q '"id":"pdqc_27w".*"default":"on"' "$TMP/prof.json" || fail "pdqc default not on"
    grep -q '"id":"ufcs120_pps65".*"default":"on"' "$TMP/prof.json" || fail "ufcs default not on"
fi

echo "== profiles.sha256 =="
# 规则/obk 内容锁定：故意改规则文件时必须同步更新 tests/profiles.sha256。
( cd "$ROOT" && sha256sum -c tests/profiles.sha256 ) || fail "profiles.sha256 check failed (update tests/profiles.sha256 when changing rules/obk)"
# 负向自检：篡改哈希清单必须失败，证明上面的校验不是恒真。
awk '{ $1 = "0000000000000000000000000000000000000000000000000000000000000000"; print }' \
    tests/profiles.sha256 > "$TMP/bad.sha256"
( cd "$ROOT" && sha256sum -c "$TMP/bad.sha256" ) >/dev/null 2>&1 && fail "profiles.sha256 negative self-test did not fail"

echo "== attribution / license =="
[ -f "$ROOT/docs/licenses/GPL-2.0.txt" ] || fail "GPL-2.0.txt missing"
grep -q 'aapplle/op13-cvchg' "$ROOT/NOTICE.md" || fail "NOTICE missing cvchg attribution"
grep -q 'GPL-2.0-only' "$ROOT/NOTICE.md" || fail "NOTICE missing GPL-2.0-only"
grep -q 'fkhorae' "$ROOT/NOTICE.md" || fail "NOTICE missing fkhorae credit"
grep -q 'op13-cvchg' "$MOD/module.prop" || fail "module.prop missing cvchg attribution"
grep -q 'op13-cvchg' "$MOD/customize.sh" || fail "installer missing cvchg attribution"
grep -q 'GPL-2.0' "$MOD/webroot/index.html" || fail "About missing GPL-2.0 wording"
grep -q 'NOTICE.md' "$ROOT/build.sh" || fail "build.sh must ship NOTICE.md"
grep -q 'GPL-2.0.txt' "$ROOT/build.sh" || fail "build.sh must ship GPL-2.0.txt"
grep -q 'op13-cvchg' "$ROOT/README.md" || fail "README missing cvchg attribution"
grep -q 'device-matrix-battery-kit-reference' "$ROOT/README.md" || fail "README missing battery-kit reference"
echo "attribution/license assertions: ok"

echo "ALL CHECKS PASSED"
