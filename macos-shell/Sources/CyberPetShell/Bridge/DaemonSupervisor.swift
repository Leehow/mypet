import Darwin
import Foundation

/// Automatically bootstraps Ring 0 `pet-stem` (+ `pet-kernel`) when the user opens the `.app` directly,
/// so double-clicking `大肥鱼.app` requires zero terminal setup!
@MainActor
final class DaemonSupervisor {
    private var managedStemProcess: Process?
    private let petHome: String

    init(petHome: String) {
        self.petHome = petHome
    }

    func ensureDaemonRunning() {
        let sockPath = petHome + "/run/stem.sock"
        if isSocketResponsive(path: sockPath) {
            return
        }

        guard let stemBin = resolveBinary(named: "pet-stem"),
              let kernelBin = resolveBinary(named: "pet-kernel") else {
            return
        }

        // Update active kernel symlink if needed
        let activeLink = petHome + "/live/pet-kernel-active"
        if !FileManager.default.fileExists(atPath: activeLink) {
            try? FileManager.default.createSymbolicLink(atPath: activeLink, withDestinationPath: kernelBin.path)
        }

        let proc = Process()
        proc.executableURL = stemBin
        var env = ProcessInfo.processInfo.environment
        env["PET_HOME"] = petHome
        env["PET_KERNEL_BIN"] = kernelBin.path
        if let repoRoot = discoverRepoRoot() {
            env["PET_REPO_ROOT"] = repoRoot
        }
        // Ensure ~/.local/bin and /opt/homebrew/bin are on PATH for `grok`, `agy`, `uv`, `rg`, etc.
        let extraPath = "\(NSHomeDirectory())/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
        if let existing = env["PATH"], !existing.isEmpty {
            env["PATH"] = "\(extraPath):\(existing)"
        } else {
            env["PATH"] = extraPath
        }
        proc.environment = env

        let logPath = petHome + "/run/stem.log"
        FileManager.default.createFile(atPath: logPath, contents: nil)
        if let handle = FileHandle(forWritingAtPath: logPath) {
            handle.seekToEndOfFile()
            proc.standardOutput = handle
            proc.standardError = handle
        }

        do {
            try proc.run()
            self.managedStemProcess = proc
        } catch {
            NSLog("CyberPet DaemonSupervisor failed to spawn pet-stem: \(error)")
        }
    }

    func shutdownIfManaged() {
        guard let proc = managedStemProcess, proc.isRunning else { return }
        proc.interrupt()
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.6) {
            if proc.isRunning {
                proc.terminate()
            }
        }
        managedStemProcess = nil
    }

    private func resolveBinary(named name: String) -> URL? {
        let fm = FileManager.default
        var candidates: [URL] = []

        // 1. Bundled inside 大肥鱼.app/Contents/MacOS/
        if let exeDir = Bundle.main.executableURL?.deletingLastPathComponent() {
            candidates.append(exeDir.appendingPathComponent(name))
        }
        // 2. Adjacent workspace kernel/target/{release,debug}/
        if let root = discoverRepoRoot() {
            candidates.append(URL(fileURLWithPath: root + "/kernel/target/release/" + name))
            candidates.append(URL(fileURLWithPath: root + "/kernel/target/debug/" + name))
        }
        // 3. ~/.pet/live/
        candidates.append(URL(fileURLWithPath: petHome + "/live/" + name))

        return candidates.first { fm.isExecutableFile(atPath: $0.path) }
    }

    private func discoverRepoRoot() -> String? {
        if let env = ProcessInfo.processInfo.environment["PET_REPO_ROOT"], !env.isEmpty {
            return env
        }
        var cur = Bundle.main.bundleURL.deletingLastPathComponent()
        for _ in 0..<6 {
            let check = cur.appendingPathComponent("kernel/Cargo.toml").path
            if FileManager.default.fileExists(atPath: check) {
                return cur.path
            }
            cur = cur.deletingLastPathComponent()
        }
        let cwdCheck = FileManager.default.currentDirectoryPath + "/kernel/Cargo.toml"
        if FileManager.default.fileExists(atPath: cwdCheck) {
            return FileManager.default.currentDirectoryPath
        }
        return nil
    }

    private func isSocketResponsive(path: String) -> Bool {
        let sock = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard sock >= 0 else { return false }
        defer { Darwin.close(sock) }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let bytes = path.utf8CString
        guard bytes.count <= MemoryLayout.size(ofValue: addr.sun_path) else { return false }
        withUnsafeMutableBytes(of: &addr.sun_path) { dst in
            bytes.withUnsafeBytes { src in dst.copyMemory(from: src) }
        }
        let rc = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sptr in
                Darwin.connect(sock, sptr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        return rc == 0
    }
}
