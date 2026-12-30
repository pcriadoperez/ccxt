// Starts a Mac app and measures it from outside, the same way for any app.
// swiftc -O measure.swift -o measure && ./measure <binary> <data folder> <warm-up seconds> <sampling seconds> [arguments for the app]
import AppKit
import Darwin

let a = CommandLine.arguments
let (binary, data, warm, span) = (a[1], a[2], Double(a[3])!, Double(a[4])!)

func family(_ root: pid_t) -> [pid_t] {
    var all = [root], i = 0
    while i < all.count {
        var kids = [pid_t](repeating: 0, count: 256)
        let n = proc_listchildpids(all[i], &kids, Int32(kids.count * MemoryLayout<pid_t>.size))
        all += kids.prefix(Int(max(n, 0))).filter { $0 > 0 }
        i += 1
    }
    return all
}
func usage(_ pid: pid_t) -> rusage_info_v6? {
    var u = rusage_info_v6()
    let ok = withUnsafeMutablePointer(to: &u) { $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V6, $0) } }
    return ok == 0 ? u : nil
}
func window(_ pid: pid_t) -> Bool {
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    return all.contains { w in
        guard (w[kCGWindowOwnerPID as String] as? pid_t) == pid, (w[kCGWindowLayer as String] as? Int) == 0, let b = w[kCGWindowBounds as String] as? [String: Double] else { return false }
        return b["Width"]! > 500 && (w[kCGWindowAlpha as String] as? Double ?? 1) > 0
    }
}
var base = mach_timebase_info()
mach_timebase_info(&base)
let ms = { (t: UInt64) in Double(t) * Double(base.numer) / Double(base.denom) / 1e6 }

let p = Process()
p.executableURL = URL(fileURLWithPath: binary)
p.arguments = Array(a.dropFirst(5)) // Electron: --use-mock-keychain, so macOS asks for no password
p.environment = ProcessInfo.processInfo.environment.merging(["HARNESS_DATA": data, "HARNESS_TIMING": "1"]) { $1 }
p.standardOutput = FileHandle.nullDevice
let log = NSTemporaryDirectory() + "measure-\(getpid()).log"
FileManager.default.createFile(atPath: log, contents: nil)
p.standardError = FileHandle(forWritingAtPath: log)
let frames = { (try? String(contentsOfFile: log, encoding: .utf8))?.components(separatedBy: "\n").filter { $0 == "frame" }.count ?? 0 }
let t0 = Date()
try! p.run()
let root = p.processIdentifier
while !window(root) && Date().timeIntervalSince(t0) < 30 { usleep(3000) }
let shown = Date().timeIntervalSince(t0) * 1000
Thread.sleep(forTimeInterval: warm)
func sample() -> (Double, Double, Double, Double, Int) {
    let all = family(root).compactMap(usage)
    return (all.map { Double($0.ri_phys_footprint) }.reduce(0, +) / 1048576, all.map { ms($0.ri_user_time + $0.ri_system_time) }.reduce(0, +),
            all.map { Double($0.ri_energy_nj) }.reduce(0, +) / 1e6, all.map { Double($0.ri_interrupt_wkups + $0.ri_pkg_idle_wkups) }.reduce(0, +), all.count)
}
let (x, f0, s0) = (sample(), frames(), Date())
Thread.sleep(forTimeInterval: span)
let (y, took) = (sample(), Date().timeIntervalSince(s0))
// Seconds since someone last touched the keyboard, mouse or trackpad: a run with less than the sampling time was disturbed.
let idle = CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: CGEventType(rawValue: ~0)!)
print(String(format: "untouched_s=%.0f frames_s=%.1f ", idle, Double(frames() - f0) / took), terminator: "")
print(String(format: "window_ms=%.0f processes=%d memory_mb=%.0f cpu_pct=%.1f energy_mw=%.1f wakeups_s=%.0f cpu_to_warm_ms=%.0f", shown, y.4, y.0, (y.1 - x.1) / took / 10, (y.2 - x.2) / took, (y.3 - x.3) / took, x.1))
kill(root, SIGTERM)
p.waitUntilExit()
