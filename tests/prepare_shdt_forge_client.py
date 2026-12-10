#!/usr/bin/env python3
"""Prepare an offline Forge client from an approved synthetic launch template, without launching."""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import uuid

KEEP_D = {
    "file.encoding", "user.language", "minecraft.launcher.brand", "minecraft.launcher.version",
    "java.net.preferIPv6Addresses", "ignoreList", "mergeModules", "libraryDirectory",
}
RESHAPE = {
    "java.io.tmpdir": "runtime-tmp", "java.library.path": "natives",
    "jna.tmpdir": "runtime-tmp", "org.lwjgl.system.SharedLibraryExtractPath": "runtime-tmp",
    "io.netty.native.workdir": "runtime-tmp",
}
OFFLINE = ("--accessToken", "--xuid", "--clientId")


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def bare(line):
    return line.strip().strip('"')


def value(tokens, flag):
    found = [i for i, t in enumerate(tokens) if t == flag]
    require(len(found) == 1 and found[0] + 1 < len(tokens), f"missing or duplicate {flag}")
    return tokens[found[0] + 1]


def after_bootstrap(tokens):
    i = tokens.index("cpw.mods.bootstraplauncher.BootstrapLauncher")
    return tokens[:i], tokens[i + 1:]


def java_arg(arg):
    require("\r" not in arg and "\n" not in arg and '"' not in arg, "non-canonical Java argument")
    # Quoted Java argfiles interpret backslashes. Normalize Windows paths to forward slashes.
    return '"' + arg.replace("\\", "/") + '"'


def prepare(template, game):
    require(template.is_absolute() and template.name == "forge.args" and template.is_file()
            and template.stat().st_size <= 65536, "provide the approved isolated forge.args, not a personal profile")
    require(game.is_absolute() and game.is_dir() and game.name == "game"
            and game.parent.name.startswith("shdt-mcp-client-accept-"), "isolated SHDT game fixture required")
    require(not (game / "saves").exists() and not (game / "forge.args").exists(), "refusing to reuse a game directory")
    require(not (game / "options.txt").exists(), "do not copy options or personal state into the fixture")
    raw = template.read_bytes()
    tokens = [bare(x) for x in raw.decode("utf-8-sig").splitlines() if x.strip()]
    require(not any(x.startswith("@") for x in tokens), "nested argument-file references are not allowed")
    jvm, client = after_bootstrap(tokens)
    require(value(client, "--launchTarget") == "forgeclient" and value(client, "--fml.forgeVersion") == "47.4.16"
            and value(client, "--fml.mcVersion") == "1.20.1", "the existing cached Forge runtime is not the required pin")
    require(all(value(client, k) == "0" for k in OFFLINE) and value(client, "--userType") == "legacy",
            "the template must be the already approved disconnected fixture with zeroed identity fields")
    require("--server" not in client and "--port" not in client and "--quickPlayMultiplayer" not in client
            and "--quickPlayRealms" not in client, "unexpected online launch target")
    require(Path(value(client, "--assetsDir")).is_absolute() and Path(value(client, "--assetsDir")).is_dir(),
            "cached asset directory unavailable")
    for k in ("-cp", "-p"):
        jars = [Path(x) for x in value(jvm, k).split(";")]
        require(jars and all(x.is_absolute() and x.is_file() for x in jars), f"cached {k} libraries unavailable")
    originals = [Path(x.split("=", 1)[1]) for x in jvm if x.startswith("-Djava.library.path=")]
    require(len(originals) == 1 and originals[0].is_absolute() and originals[0].is_dir(),
            "approved native library directory unavailable")
    mods = list((game / "mods").iterdir())
    require(len(mods) == 1 and mods[0].stem.startswith("shdt-tick-capture-forge-1.20.1-")
            and mods[0].suffix == ".jar", "no additional mod or probe can enter the acceptance run")
    natives = game / "natives"
    tmp = game / "runtime-tmp"
    natives.mkdir()
    tmp.mkdir()
    for n in sorted(originals[0].iterdir()):
        if n.is_file() and n.suffix.lower() == ".dll":
            shutil.copyfile(n, natives / n.name)
    jvm_out = ["-Xms384m", "-Xmx2048m", "-XX:ActiveProcessorCount=4"]
    for t in jvm:
        if t.startswith(("-javaagent", "-agentlib", "-agentpath")):
            raise RuntimeError("the approved template must not attach arbitrary agents")
        if t.startswith(("-Xms", "-Xmx", "-XX:ActiveProcessorCount")):
            continue
        if t.startswith("-D"):
            p = t[2:].split("=", 1)[0]
            if p in RESHAPE:
                jvm_out.append(f"-D{p}={game / RESHAPE[p]}")
            elif p in KEEP_D:
                jvm_out.append(t)
        else:
            jvm_out.append(t)
    replace = {
        "--gameDir": str(game), "--width": "640", "--height": "480", "--username": "SHDTMcpQA",
        "--uuid": uuid.uuid5(uuid.NAMESPACE_DNS, "shdt-mcp-acceptance-isolated-qa").hex,
    }
    c = []
    for i in range(0, len(client), 2):
        key, val = client[i:i+2]
        require(key.startswith("--") and not val.startswith("--"), "unsupported client argument template")
        if key != "--quickPlaySingleplayer":
            c.extend((key, replace.get(key, val)))
    raw_out = ("\n".join(java_arg(x) for x in jvm_out + ["cpw.mods.bootstraplauncher.BootstrapLauncher"] + c)
               + "\n").encode("utf-8")
    (game / "forge.args").write_bytes(raw_out)
    (game / "fixture-info.json").write_text(json.dumps({
        "mode": "fresh-offline-integrated", "forge": "1.20.1-47.4.16", "heap_mb_max": 2048,
        "template_sha256": hashlib.sha256(raw).hexdigest(), "launch_args_sha256": hashlib.sha256(raw_out).hexdigest(),
        "jar_sha256": hashlib.sha256(mods[0].read_bytes()).hexdigest(), "native_dll_count": len(list(natives.glob("*.dll"))),
        "automatic_world_open": False, "launched": False,
    }, indent=2) + "\n", encoding="utf-8")
    print("Prepared isolated headful Forge arguments; no game launched and no existing world copied.")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--template", type=Path, required=True)
    p.add_argument("--game", type=Path, required=True)
    a = p.parse_args()
    prepare(a.template, a.game)


if __name__ == "__main__":
    main()
