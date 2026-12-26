const show = (r) => rokan.log(`code=${r.code} stdout=${r.stdout} stderr=${r.stderr}`);

export const actions = {
  run() {
    show(rokan.exec("printf", ["%s|", "a b", "$HOME", "'q'", "*", "7"]));
    const nul = rokan.exec("cat", [], { stdin: "from stdin\0with nul" });
    rokan.log(`code=${nul.code} stdout=${JSON.stringify(nul.stdout)} stderr=${nul.stderr}`);
    show(rokan.exec("sh", ["-c", "echo out; echo err >&2; exit 3"]));
    show(rokan.exec("sh", ["-c", "kill -9 $$"]));
    show(rokan.exec("/bin/sh", ["-c", "echo absolute"]));
    show(rokan.exec("printf", ["\\377\\n"]));
  },
};
