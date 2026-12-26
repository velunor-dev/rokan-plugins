// A fixed service or log with no value for this host's package manager is left out of the services and logs lists.
// A plugin must name every package manager it supports, so this happens only on a host the plugin does not support
// (the tool runs it there all the same). The calls are skipped on pacman hosts, where the entries do apply.
export {};
