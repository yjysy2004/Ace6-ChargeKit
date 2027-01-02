/* cvchg WebUI KernelSU Bridge 与串行写队列 */
(function (root) {
  "use strict";

  var C = root.CVCHG.constants;
  var P = root.CVCHG.parsers;

  var cbSeq = 0;
  var mutationGen = 0;
  var mutationQueue = Promise.resolve();
  var pendingMutationCount = 0;

  function hasKsu() {
    return !!(root.ksu && (typeof root.ksu.spawn === "function" || typeof root.ksu.exec === "function"));
  }

  function hasKsuSpawn() {
    return !!(root.ksu && typeof root.ksu.spawn === "function");
  }

  function resolveModuleDir() {
    var dir = "";
    try {
      if (root.ksu && typeof root.ksu.moduleInfo === "function") {
        var info = root.ksu.moduleInfo();
        if (info && typeof info === "object") {
          dir = info.moduleDir || info.dir || info.path || "";
        } else if (typeof info === "string") {
          var m = info.match(/"moduleDir"\s*:\s*"([^"]+)"/);
          if (m) dir = m[1];
        }
      }
    } catch (e) { dir = ""; }
    return P.isSafeDir(dir) ? dir : C.DEFAULT_MODULE_DIR;
  }

  var moduleDir = resolveModuleDir();

  // 通过 KernelSU WebViewInterface.spawn 真异步执行命令，避免 ksu.exec 同步阻塞 WebView JS 主线程
  function execViaSpawn(cmd, timeoutMs) {
    return new Promise(function (resolve) {
      var name = "__cvchg_sp_" + (++cbSeq) + "_" + Date.now();
      var done = false;
      var outLines = [];
      var errLines = [];
      var timer = setTimeout(function () { finish(-2, outLines.join("\n"), "timeout"); }, timeoutMs);

      function finish(code, out, err) {
        if (done) return;
        done = true;
        clearTimeout(timer);
        try { delete root[name]; } catch (e) { root[name] = undefined; }
        var numCode = (code === null || code === undefined || code === "") ? -1 : Number(code);
        if (!isFinite(numCode)) numCode = -1;
        resolve({
          code: numCode,
          out: out == null ? "" : String(out),
          err: err == null ? "" : String(err)
        });
      }

      root[name] = {
        stdout: {
          emit: function (ev, data) {
            if (ev === "data" && data != null) outLines.push(String(data));
          }
        },
        stderr: {
          emit: function (ev, data) {
            if (ev === "data" && data != null) errLines.push(String(data));
          }
        },
        emit: function (ev, arg) {
          if (ev === "exit") {
            finish(arg, outLines.join("\n"), errLines.join("\n"));
          } else if (ev === "error") {
            finish(-1, outLines.join("\n"), String(arg || "spawn_error"));
          }
        }
      };

      try {
        root.ksu.spawn(cmd, "[]", "{}", name);
      } catch (e) {
        finish(-1, "", String((e && e.message) || e));
      }
    });
  }

  function execAsync(cmd, timeoutMs) {
    timeoutMs = timeoutMs || C.OP_TIMEOUT_MS;
    if (!hasKsu()) {
      return Promise.resolve({ code: -1, out: "", err: "no_ksu" });
    }
    if (hasKsuSpawn()) {
      return execViaSpawn(cmd, timeoutMs);
    }
    return new Promise(function (resolve) {
      var name = "__cvchg_cb_" + (++cbSeq) + "_" + Date.now();
      var done = false;
      var timer = setTimeout(function () { finish(-2, "", "timeout"); }, timeoutMs);

      function finish(code, out, err) {
        if (done) return;
        done = true;
        clearTimeout(timer);
        try { delete root[name]; } catch (e) { root[name] = undefined; }
        var numCode = (code === null || code === undefined || code === "") ? -1 : Number(code);
        if (!isFinite(numCode)) numCode = -1;
        resolve({
          code: numCode,
          out: out == null ? "" : String(out),
          err: err == null ? "" : String(err)
        });
      }

      root[name] = function (a, b, c) {
        if (a && typeof a === "object") finish(a.errno, a.stdout, a.stderr);
        else finish(a, b, c);
      };

      try {
        var ret3 = root.ksu.exec(cmd, "{}", name);
        if (ret3 && typeof ret3.then === "function") {
          ret3.then(function (r) {
            if (r && typeof r === "object") finish(r.errno, r.stdout, r.stderr);
            else finish(0, r, "");
          })["catch"](function (e) { finish(-1, "", String(e)); });
        }
      } catch (e3) {
        try {
          var ret2 = root.ksu.exec(cmd, name);
          if (ret2 && typeof ret2.then === "function") {
            ret2.then(function (r) {
              if (r && typeof r === "object") finish(r.errno, r.stdout, r.stderr);
              else finish(0, r, "");
            })["catch"](function (e) { finish(-1, "", String(e)); });
          }
        } catch (e2) {
          try {
            var out = root.ksu.exec(cmd);
            if (out && typeof out.then === "function") {
              out.then(function (r) {
                if (r && typeof r === "object") finish(r.errno, r.stdout, r.stderr);
                else finish(0, r, "");
              })["catch"](function (e1) { finish(-1, "", String(e1)); });
            } else {
              finish(0, String(out == null ? "" : out), "");
            }
          } catch (e1) {
            finish(-1, "", String((e1 && e1.message) || e1));
          }
        }
      }
    });
  }

  function sh(args) {
    return "MODDIR=" + moduleDir + " " + moduleDir + "/bin/cvchg webui " + args;
  }

  function binCmd(subcmd) {
    return "MODDIR=" + moduleDir + " " + moduleDir + "/bin/cvchg " + subcmd;
  }

  // 串行化所有写配置/节点/删除类操作，避免快速连点导致并发写竞争
  function enqueueMutation(fn) {
    pendingMutationCount++;
    var next = mutationQueue.then(fn, fn).then(function () {
      pendingMutationCount = Math.max(0, pendingMutationCount - 1);
    }, function (err) {
      pendingMutationCount = Math.max(0, pendingMutationCount - 1);
      console.error("[mutation]", err);
    });
    mutationQueue = next;
    return next;
  }

  function bumpMutationGen() {
    mutationGen++;
    return mutationGen;
  }

  function getMutationGen() {
    return mutationGen;
  }

  function getPendingMutationCount() {
    return pendingMutationCount;
  }

  root.CVCHG.bridge = {
    hasKsu: hasKsu,
    hasKsuSpawn: hasKsuSpawn,
    resolveModuleDir: resolveModuleDir,
    execAsync: execAsync,
    sh: sh,
    binCmd: binCmd,
    enqueueMutation: enqueueMutation,
    bumpMutationGen: bumpMutationGen,
    getMutationGen: getMutationGen,
    getPendingMutationCount: getPendingMutationCount
  };
})(window);
