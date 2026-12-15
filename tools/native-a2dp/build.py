"""Build only in a private directory. Never sign, stage or install a driver."""
import argparse
import hashlib
import io
import json
import math
import re
import shutil
import struct
import subprocess
import tempfile
import urllib.request
import wave
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUTPUT = HERE.parents[1] / "build" / "native-a2dp"
REV = "b616e01a514af840e99d454051175b4a50518f54"
URL = f"https://codeload.github.com/yariktop133/ldac-a2dp-windows/zip/{REV}"
DIGEST = "73dcdf3c6d0d18106f32adc56fa2ba945037be280a39cae53c270efa8f80272e"
PROFILES = (("110b", "Device", "A2dp"), ("110e", "Avrcp", "Avrcp"), ("110c", "Idle", "Idle"))
KIT = "10.0.26100.0"


def hardware_id(profile):
    return rf"BTHENUM\{{0000{profile}-0000-1000-8000-00805f9b34fb}}_VID&0002054c_PID&0df0"


def model_lines():
    return "\n".join(f"%LdacA2dp.{label}Desc% = LdacA2dp_{label}, {hardware_id(uuid)}"
                     for uuid, label, _ in PROFILES)


def check_models(text):
    models = [line.strip() for line in text.splitlines() if line.strip() and not line.startswith(";")]
    if models != model_lines().splitlines():
        raise ValueError("Unexpected or missing XM5 driver binding")


def source_archive(archive):
    with archive.open("rb") as stream:
        data = stream.read(1024 * 1024)
    if hashlib.sha256(data).hexdigest() != DIGEST:
        raise ValueError("Source SHA-256 mismatch. Review the archive before updating the pin.")
    return zipfile.ZipFile(io.BytesIO(data))


def edit(path, before, after):
    data = path.read_text(encoding="utf-8")
    if data.count(before) != 1:
        raise ValueError(f"Unexpected source layout: {path.name}")
    path.write_text(data.replace(before, after), encoding="utf-8")


def prepare(src):
    driver = src / "driver/LdacA2dp"
    template = (driver / "LdacA2dp.inx").read_text()
    first = template.index("; JBL Live 780NC")
    last = template.index("\n[LdacA2dp_Device.NT]", first)
    inf = template[:first] + "; BlueCaster experimental WH-1000XM5 only\n" + model_lines() + "\n" + template[last:]
    inf = (inf.replace("LdacA2dp.sys", "BlueCasterXm5.sys").replace("LdacA2dp.cat", "BlueCasterXm5.cat")
           .replace("Service = LdacA2dp,", "Service = BlueCasterXm5,")
           .replace('"LDAC A2DP Project"', '"BlueCaster XM5 research fork"')
           .replace('"LDAC A2DP"', '"BlueCaster XM5 (experimental)"'))
    if inf.count("Service = BlueCasterXm5,") != 6 or "LdacA2dp.sys" in inf:
        raise ValueError("Unexpected service identity")
    (driver / "LdacA2dp.inx").write_text(inf, encoding="ascii")

    # Keep the matched model equally narrow at DeviceAdd, even if manually bound.
    entries = [f'    {{ L{json.dumps(hardware_id(uuid))}, Role{role} }},'
               for uuid, _, role in PROFILES]
    (driver / "models.h").write_text(
        "static const struct { const wchar_t *id; DEVICE_ROLE role; } xm5Profiles[] = {\n"
        + "\n".join(entries) + "\n};\n", encoding="ascii")
    shutil.copyfile(HERE / "profile.h", driver / "profile.h")
    # Private interface shared only by this build of the engine and XM5 driver.
    edit(driver / "public.h", "/* {365d7148-308e-4162-924f-06c40d52b82e} */",
         "/* BlueCaster XM5 {89a457cf-d565-4dc7-8da9-387964f252c1} */")
    edit(driver / "public.h", "0x365d7148, 0x308e, 0x4162, 0x92, 0x4f, 0x06, 0xc4, 0x0d, 0x52, 0xb8, 0x2e",
         "0x89a457cf, 0xd565, 0x4dc7, 0x8d, 0xa9, 0x38, 0x79, 0x64, 0xf2, 0x52, 0xc1")
    cfile = driver / "driver.c"
    code = cfile.read_text()
    start = code.index("/* Which of the headphones")
    end = code.index("NTSTATUS LdacA2dpEvtDeviceAdd", start)
    edit(cfile, code[start:end], '#include "models.h"\n#include "profile.h"\n\n')
    edit(cfile, "    role = DetectRole(DeviceInit);", """    // BlueCaster: do not default an unrecognised or unreadable node to A2DP.
    WCHAR ids[512] = {0};
    ULONG got = 0;
    status = WdfFdoInitQueryProperty(DeviceInit, DevicePropertyHardwareID, sizeof(ids), ids, &got);
    if (!NT_SUCCESS(status))
        return status;
    if (got > sizeof(ids) || got % sizeof(WCHAR) || !Xm5Role(ids, got / sizeof(WCHAR), &role))
        return STATUS_NOT_SUPPORTED;""")

    # Keep service setup and the upstream installer out of the executable.
    shutil.copyfile(HERE / "engine.cpp", src / "service/engine.cpp")
    edit(src / "CMakeLists.txt", "    service/winsvc.cpp tools/ldacenc/wav.c)", "    tools/ldacenc/wav.c)")
    edit(src / "CMakeLists.txt", "add_executable(ldacsvc service/main.cpp)\ntarget_link_libraries(ldacsvc PRIVATE ldacsvc_core)",
         "add_executable(bluecaster-xm5-engine service/engine.cpp)\n"
         "target_link_libraries(bluecaster-xm5-engine PRIVATE ldacsvc_core shell32)\n"
         "target_link_options(bluecaster-xm5-engine PRIVATE /DEPENDENTLOADFLAG:0x800)")
    # Working directory selected by the parent. No global settings or service writes.
    edit(src / "service/settings.cpp", r'''    const char *pd = getenv("ProgramData");
    return std::string(pd ? pd : "C:\\ProgramData") + "\\LdacA2dp";''',
         '    return "LdacA2dp";  // BlueCaster: relative to the private session folder')
    edit(src / "service/svc.h", "struct SessionOptions {",
         "struct SessionOptions {\n    std::string request; // BlueCaster: private one-shot profile")
    edit(src / "service/session.cpp", "    LoadSettings(address.empty() ? std::string() : FormatAddress(addr), settings, note);",
         """    // BlueCaster: never start with defaults for an unknown headset.
    if (!ParseSettings(o.request, FormatAddress(addr), settings, note))
        return SessionEnd::Error;""")
    return driver


def run(*args, cwd, **options):
    return subprocess.run(list(map(str, args)), cwd=cwd, check=True, **options)


def build_driver(driver, folder, wdk):
    km = wdk / "Include" / KIT / "km"
    lib = wdk / "Lib" / KIT / "km/x64"
    kmdf = wdk / "Lib/wdf/kmdf/x64/1.31"
    avdtp = driver.parents[1] / "avdtp"
    sources = [driver / f"{name}.c" for name in ("driver", "l2cap", "avdtp_glue", "ioctl", "audio", "avrcp_glue")]
    sources += [avdtp / "src" / f"{name}.c" for name in ("avdtp_msg", "a2dp_codec", "avdtp_source", "avdtp_media", "avrcp")]
    includes = [km, km / "crt", km / "acx/km/1.1", wdk / "Include/wdf/kmdf/1.31",
                wdk / "Include" / KIT / "shared"]
    run("cl.exe", "/nologo", "/c", "/kernel", "/O2", "/W4", "/WX", "/Zp8", "/GS", "/Zl", "/Gy", "/GF",
        "/guard:cf", "/D_AMD64_", "/DAMD64", "/D_WIN64", "/D_WIN32_WINNT=0x0A00", "/DNTDDI_VERSION=0x0A00000C",
        "/DWINVER=0x0A00", "/DKMDF_VERSION_MAJOR=1", "/DKMDF_VERSION_MINOR=31", "/DACX_VERSION_MAJOR=1",
        "/DACX_VERSION_MINOR=1", "/DUNICODE", "/D_UNICODE", "/external:W3",
        *(f"/external:I{p}" for p in includes), f"/I{avdtp / 'include'}", *sources, cwd=folder)
    run("link.exe", "/nologo", "/driver", "/subsystem:native,10.00", "/entry:FxDriverEntry", "/nodefaultlib",
        "/machine:x64", "/dynamicbase", "/nxcompat", "/integritycheck", "/guard:cf", "/opt:ref", "/opt:icf",
        "/out:BlueCasterXm5.sys", f"/libpath:{lib}", f"/libpath:{kmdf}", *(f"{s.stem}.obj" for s in sources),
        "ntoskrnl.lib", "hal.lib", "wmilib.lib", "wdfldr.lib", "wdfdriverentry.lib", "BufferOverflowFastFailK.lib",
        "ksguid.lib", "vhfkm.lib", lib / "acx/km/1.1/acxstub.lib", cwd=folder)
    inf = folder / "BlueCasterXm5.inf"
    shutil.copyfile(driver / "LdacA2dp.inx", inf)
    run(wdk / "bin" / KIT / "x64/stampinf.exe", "-f", inf, "-a", "amd64", "-k", "1.31",
        "-d", "*", "-v", "0.1.0.0", cwd=folder)
    data = inf.read_text(encoding="ascii")
    section = data.split("[LdacA2dp.NTamd64.10.0...22621]", 1)[1].split("[", 1)[0]
    check_models(section)
    if "$ARCH$" in data or "$KMDFVERSION$" in data or "KmdfLibraryVersion = 1.31" not in data:
        raise ValueError("Incomplete WDK substitutions")


def simulate(exe, folder):
    # No capture, playback, hardware or installed driver. Distinct stereo channels.
    with wave.open(str(folder / "tone.wav"), "wb") as wav:
        wav.setparams((2, 2, 48000, 0, "NONE", "none"))
        wav.writeframes(b"".join(struct.pack("<hh", int(1700*math.sin(i/19)), int(1700*math.sin(i/25)))
                                 for i in range(96000)))
    for mode, bitrate in (("SQ", 660), ("HQ", 990)):
        config = dict(codec="LDAC", rate44=False, rate48=True, rate88=False, rate96=False,
                      channelMode="Stereo", quality=mode, bits24=True, adaptive=True)
        request = json.dumps({"devices": {"02:00:00:00:00:01": config}}) + "\n"
        result = run(exe, "--simulate", cwd=folder, input=request, capture_output=True, text=True, timeout=15)
        frames = (folder / "frames.ldac").read_bytes()
        if ("simulated link, LDAC 48000 Hz Stereo" not in result.stdout or
                f"LDAC {mode} + ABR" not in result.stdout or f"{bitrate} kbps" not in result.stdout or
                not re.search(r"[1-9]\d* packets sent, 0 dropped", result.stdout) or
                not frames.startswith(b"\xaa") or len(frames) < 50000):
            raise RuntimeError(f"Unexpected simulation output: {result.stdout}")
        print(f"Simulated LDAC {bitrate} kbps, {len(frames)} bytes, no dropped packets")
    for address in ("", "00:00:00:00:00:00", "invalid"):
        rejection = subprocess.run([exe, "--device"], cwd=folder, input=address + "\n", text=True, timeout=5)
        if rejection.returncode != 2:
            raise RuntimeError("Missing or malformed headset address was not rejected")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, help="Use a local copy of the pinned GitHub ZIP")
    parser.add_argument("--wdk", type=Path, help="Also build the unsigned x64 driver using this WDK root")
    args = parser.parse_args()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    archive = args.archive or OUTPUT / f"{REV}.zip"
    if not args.archive and not archive.exists():
        urllib.request.urlretrieve(URL, archive)
    with tempfile.TemporaryDirectory(dir=OUTPUT) as directory:
        work = Path(directory)
        with source_archive(archive) as package:
            package.extractall(work)
        src = work / f"ldac-a2dp-windows-{REV}"
        driver = prepare(src)
        run("cl.exe", "/nologo", "/W4", "/WX", f"/I{driver}", HERE / "test_profile.c", cwd=work)
        run(work / "test_profile.exe", cwd=work)
        if args.wdk:
            build_driver(driver, work, args.wdk.resolve())
        run("cmake", "-S", src, "-B", "out", "-G", "Ninja", "-DCMAKE_BUILD_TYPE=Release", cwd=work)
        run("cmake", "--build", "out", "--parallel", "4", "--target",
            "bluecaster-xm5-engine", "avdtp_tests", "service_tests", cwd=work)
        run("ctest", "--test-dir", "out", "-V", cwd=work)
        exe = work / "out/bluecaster-xm5-engine.exe"
        simulate(exe, work)
        shutil.copyfile(exe, OUTPUT / exe.name)
        if args.wdk:
            for artifact in ("BlueCasterXm5.sys", "BlueCasterXm5.inf"):
                shutil.copyfile(work / artifact, OUTPUT / artifact)
        for notice in ("NOTICE", "LICENSE"):
            shutil.copyfile(src / notice, OUTPUT / notice)
    print(f"Local research build in {OUTPUT}. No signing or installation.")


if __name__ == "__main__":
    main()
