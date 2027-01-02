#!/usr/bin/env python3
"""Embed the GPL engine SPA into the ChargeKit page (one webroot, one UI).

- engine CSS is scoped under #engine-root (so it cannot restyle ChargeKit).
- engine body markup is injected into the #engine-root placeholder of ChargeKit index.html.
- engine JS is loaded after ChargeKit app.js; engine toast id is renamed to avoid collision.
- No separate engine/index.html page is shipped.
"""
from __future__ import annotations
import re
import sys
from pathlib import Path

PREFIX = "#engine-root"


def split_top(s: str, sep: str) -> list[str]:
    out, buf, depth, quote, esc = [], [], 0, "", False
    i = 0
    while i < len(s):
        c = s[i]
        if quote:
            buf.append(c)
            if esc:
                esc = False
            elif c == "\\":
                esc = True
            elif c == quote:
                quote = ""
            i += 1
            continue
        if c in "\"'":
            quote = c; buf.append(c); i += 1; continue
        if c in "([":
            depth += 1
        elif c in ")]":
            depth = max(0, depth - 1)
        if c == sep and depth == 0:
            out.append("".join(buf)); buf = []; i += 1; continue
        buf.append(c); i += 1
    out.append("".join(buf))
    return out


def first_compound_end(sel: str) -> int:
    depth, quote, esc = 0, "", False
    for i, c in enumerate(sel):
        if quote:
            if esc: esc = False
            elif c == "\\": esc = True
            elif c == quote: quote = ""
            continue
        if c in "\"'": quote = c; continue
        if c in "([": depth += 1
        elif c in ")]": depth = max(0, depth - 1)
        elif depth == 0 and (c.isspace() or c in ">+~"):
            return i
    return len(sel)


def scope_selector(sel: str) -> str:
    sel = sel.strip()
    if not sel:
        return sel
    # :root variable definitions / theme rules
    if sel == ":root":
        return ":root"
    if sel.startswith(":root"):
        rest = sel[len(":root"):]
        # keep theme variables scoped to the engine root: html[...] #engine-root
        if rest.startswith(("[", ":")):
            end = first_compound_end(rest)
            compound, tail = rest[:end], rest[end:]
            root = "html" + compound + " " + PREFIX
            return (root + tail).strip()
        return PREFIX + " " + sel
    if sel.startswith(("html", "body")):
        # insert the engine root right after the first compound selector:
        #   html.theme-switching * -> html.theme-switching #engine-root *
        #   html.modal-open       -> html.modal-open #engine-root
        end = first_compound_end(sel)
        head, tail = sel[:end], sel[end:]
        return (head + " " + PREFIX + tail).strip()
    if sel.startswith("*"):
        return PREFIX + " " + sel
    return PREFIX + " " + sel


def scope_css(css: str) -> str:
    out: list[str] = []
    i, n = 0, len(css)
    while i < n:
        # copy whitespace/comments
        if css.startswith("/*", i):
            j = css.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append(css[i:j]); i = j; continue
        if css[i].isspace():
            out.append(css[i]); i += 1; continue
        # read prelude up to '{' or ';'
        start = i
        quote, esc, depth = "", False, 0
        while i < n:
            c = css[i]
            if quote:
                if esc: esc = False
                elif c == "\\": esc = True
                elif c == quote: quote = ""
                i += 1; continue
            if c in "\"'":
                quote = c; i += 1; continue
            if c == "(":
                depth += 1
            elif c == ")":
                depth = max(0, depth - 1)
            if depth == 0 and c in "{;":
                break
            i += 1
        prelude = css[start:i].strip()
        if i >= n:
            out.append(css[start:]); break
        if css[i] == ";":
            # @import / @charset etc.
            out.append(css[start:i + 1]); i += 1; continue
        # find matching close brace
        j = i + 1
        depth = 1; quote = ""; esc = False
        while j < n and depth:
            c = css[j]
            if quote:
                if esc: esc = False
                elif c == "\\": esc = True
                elif c == quote: quote = ""
            else:
                if c in "\"'": quote = c
                elif c == "{": depth += 1
                elif c == "}": depth -= 1
            j += 1
        body = css[i + 1:j - 1]
        low = prelude.lower()
        if low.startswith(("@media", "@supports", "@starting-style", "@layer", "@container", "@document", "@scope")):
            out.append(prelude + "{" + scope_css(body) + "}")
        elif low.startswith(("@keyframes", "@-webkit-keyframes", "@font-face", "@page", "@property", "@counter-style")):
            out.append(prelude + "{" + body + "}")
        else:
            sels = split_top(prelude, ",")
            out.append(",".join(scope_selector(x) for x in sels) + "{" + body + "}")
        i = j
    return "".join(out)


def main() -> int:
    if len(sys.argv) != 6:
        print("usage: embed-engine-ui.py <ck_index> <engine_index> <engine_css> <engine_js_dir> <out_root>", file=sys.stderr)
        return 2
    ck_index = Path(sys.argv[1]); eng_index = Path(sys.argv[2]); eng_css = Path(sys.argv[3])
    eng_js = Path(sys.argv[4]); out_root = Path(sys.argv[5])
    html = ck_index.read_text(encoding="utf-8")
    ebody = eng_index.read_text(encoding="utf-8")
    m = re.search(r"<body[^>]*>(.*)</body>", ebody, re.S)
    if not m:
        print("engine index.html has no body", file=sys.stderr); return 1
    body = m.group(1)
    # drop inline/external <script> tags from the engine body; we add them explicitly later
    body = re.sub(r"<script\b[^>]*>.*?</script>\s*", "", body, flags=re.S | re.I)
    body = re.sub(r"<script\b[^>]*/>\s*", "", body, flags=re.I)
    body = body.replace('id="toast"', 'id="cvToast"')
    if 'id="engine-root"' not in html:
        print("ChargeKit index.html lacks #engine-root placeholder", file=sys.stderr); return 1
    if "</div>" not in html:
        print("ChargeKit index.html malformed", file=sys.stderr); return 1
    # replace the empty placeholder <div id="engine-root"></div> (allow whitespace)
    pat = re.compile(r'<div id="engine-root">\s*</div>')
    if not pat.search(html):
        print("ChargeKit index.html #engine-root placeholder is not empty div", file=sys.stderr); return 1
    html = pat.sub(lambda _m: '<div id="engine-root">\n' + body + '\n</div>', html, count=1)
    # engine CSS (already scoped) + embedded overrides
    css = scope_css(eng_css.read_text(encoding="utf-8"))
    css += """

/* ---- embedded GPL engine inside ChargeKit page ---- */
#engine-root{position:relative;height:100%;overflow:hidden;}
#engine-root .app{height:100%;max-width:none;}
#engine-root .edge-blur,#engine-root .busybar,#engine-root .coui-dock,#engine-root .sheet-mask,#engine-root .coui-toast{position:absolute;}
#engine-root .edge-blur{max-width:none;}
/* 引擎三页（总览/调参/诊断）已并入顶部导航；隐藏引擎自带底栏，避免双导航 */
#engine-root .coui-dock{display:none !important;}
#engine-root .tab-panel{padding-bottom:28px;}
#engine-root .top-badge{max-width:52%;}
"""
    eng_out = out_root / "webroot" / "engine"
    (eng_out / "js").mkdir(parents=True, exist_ok=True)
    (eng_out / "engine.css").write_text(css, encoding="utf-8")
    # copy JS and patch toast id / default module dir
    order = ["constants.js", "parsers.js", "state.js", "bridge.js", "ui.js", "csv.js", "adv.js", "tuning.js", "status.js", "main.js"]
    for name in order:
        src = eng_js / name
        if not src.is_file():
            print(f"missing engine js: {src}", file=sys.stderr); return 1
        js = src.read_text(encoding="utf-8")
        if name == "ui.js":
            js = js.replace('$("toast")', '$("cvToast")')
        if name == "constants.js":
            js = js.replace('DEFAULT_MODULE_DIR = "/data/adb/modules/cvchg"',
                            'DEFAULT_MODULE_DIR = "/data/adb/modules/cvchg"')
        (eng_out / "js" / name).write_text(js, encoding="utf-8")
    # inject stylesheet + scripts into index.html
    if 'href="engine/engine.css"' not in html:
        html = html.replace("</head>", '<link rel="stylesheet" href="engine/engine.css">\n</head>', 1)
    scripts = "\n".join(f'<script src="engine/js/{n}"></script>' for n in order)
    if 'engine/js/main.js' not in html:
        html = html.replace('<script src="app.js"></script>',
                            '<script src="app.js"></script>\n' + scripts, 1)
    ck_index.write_text(html, encoding="utf-8")
    print(f"embedded engine UI: {out_root} (js={len(order)}, css={len(css)} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
