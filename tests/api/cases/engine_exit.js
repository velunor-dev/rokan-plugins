// The engine process dies without sending a result: the caller reports it instead of hanging or guessing.
export const actions = {
  run() {
    rokan.log("before");
    rokan.exec("sh", ["-c", "kill -9 $PPID; sleep 5"]);
  },
};
