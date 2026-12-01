import CryptoKit
import Darwin
import Foundation

private struct UpdateError: LocalizedError {
    var errorDescription: String?

    init(_ message: String) {
        errorDescription = message
    }
}

@discardableResult
private func run(_ executable: String, _ arguments: [String]) throws -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    try process.run()
    let output = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { throw UpdateError(output) }
    return output
}

private func waitForExit(_ pid: Int32) throws {
    let deadline = ProcessInfo.processInfo.systemUptime + 45
    repeat {
        if kill(pid, 0) == -1 && errno == ESRCH { return }
        Thread.sleep(forTimeInterval: 0.1)
    } while ProcessInfo.processInfo.systemUptime < deadline
    throw UpdateError("The application did not exit before the update.")
}

private func verifyArchive(_ archive: URL, size: UInt64, digest: String) throws {
    let info = try archive.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
    guard info.isRegularFile == true, info.isSymbolicLink != true else {
        throw UpdateError("The Mac update archive is not a regular file.")
    }
    let file = try FileHandle(forReadingFrom: archive)
    defer { try? file.close() }
    guard try file.seekToEnd() == size else { throw UpdateError("Mac update size mismatch.") }
    try file.seek(toOffset: 0)
    var hash = SHA256()
    while let chunk = try file.read(upToCount: 1024 * 1024), !chunk.isEmpty {
        hash.update(data: chunk)
    }
    guard hash.finalize().map({ String(format: "%02x", $0) }).joined() == digest else {
        throw UpdateError("Mac update SHA-256 mismatch.")
    }
}

private func bundleInfo(_ bundle: URL) throws -> [String: Any] {
    let info = try bundle.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
    guard info.isDirectory == true, info.isSymbolicLink != true else {
        throw UpdateError("The Mac app bundle is missing or is a symbolic link.")
    }
    let plist = try Data(contentsOf: bundle.appendingPathComponent("Contents/Info.plist"))
    guard let dictionary = try PropertyListSerialization.propertyList(from: plist, format: nil) as? [String: Any] else {
        throw UpdateError("Invalid Mac app bundle metadata.")
    }
    return dictionary
}

private func apply() throws {
    let args = CommandLine.arguments
    guard args.count == 9, let size = UInt64(args[3]), size > 0, size <= 1024 * 1024 * 1024,
          let desktop = Int32(args[6]), desktop > 1, let backend = Int32(args[7]), backend > 1,
          ["adhoc", "notarized"].contains(args[8]) else {
        throw UpdateError("Invalid arguments for the Mac update worker.")
    }
    let manager = FileManager.default
    let archive = URL(fileURLWithPath: args[1])
    let updates = archive.deletingLastPathComponent()
    let marker = updates.appendingPathComponent("applying")
    try Data(String(getpid()).utf8).write(to: marker, options: .atomic)
    let worker = URL(fileURLWithPath: args[0]).deletingLastPathComponent()
    defer {
        try? manager.removeItem(at: marker)
        try? manager.removeItem(at: worker)
    }
    let failure = updates.appendingPathComponent("update-error.txt")
    do {
        try waitForExit(desktop)
        try waitForExit(backend)
        let bundle = URL(fileURLWithPath: args[5]).standardizedFileURL
        let parent = bundle.deletingLastPathComponent()
        let installDirectories = ["/Applications", manager.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path]
        let identifier = "com.localmeetingnotes.desktop"
        guard bundle.lastPathComponent == "Local Meeting Notes.app", installDirectories.contains(parent.path),
              try bundleInfo(bundle)["CFBundleIdentifier"] as? String == identifier else {
            throw UpdateError("The existing Mac app is outside a supported installation directory.")
        }
        let staging = parent.appendingPathComponent(".lmn-update-" + UUID().uuidString)
        try manager.createDirectory(at: staging, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        defer { try? manager.removeItem(at: staging) }

        let snapshot = staging.appendingPathComponent("update.zip")
        try manager.copyItem(at: archive, to: snapshot)
        // The running app authenticated this digest with the release key. Recheck the exact file we unpack.
        try verifyArchive(snapshot, size: size, digest: args[2])
        try run("/usr/bin/ditto", ["-x", "-k", snapshot.path, staging.path])
        let candidate = staging.appendingPathComponent(bundle.lastPathComponent)
        let info = try bundleInfo(candidate)
        guard info["CFBundleIdentifier"] as? String == identifier,
              info["CFBundleShortVersionString"] as? String == args[4],
              info["CFBundleExecutable"] as? String == "Local Meeting Notes" else {
            throw UpdateError("The Mac app in the update does not match the installed product and expected version.")
        }
        try run("/usr/bin/codesign", ["--verify", "--strict", "--deep", candidate.path])
        if args[8] == "notarized" {
            let prefix = "designated => "
            let requirements = try run("/usr/bin/codesign", ["-d", "-r-", bundle.path])
            guard let line = requirements.split(whereSeparator: \.isNewline).first(where: { $0.hasPrefix(prefix) }) else {
                throw UpdateError("The existing Mac code-signing requirement is unavailable.")
            }
            try run("/usr/bin/codesign", ["--verify", "--strict", "--deep", "-R", String(line.dropFirst(prefix.count)), candidate.path])
            try run("/usr/sbin/spctl", ["--assess", "--type", "execute", candidate.path])
        }
        // Both bundles are on the same volume. A denied or interrupted swap leaves a complete app installed.
        if renamex_np(candidate.path, bundle.path, UInt32(RENAME_SWAP)) != 0 {
            let error = errno
            throw UpdateError("The Mac app could not be replaced: \(String(cString: strerror(error)))")
        }
        try? manager.removeItem(at: archive)
        try? manager.removeItem(at: failure)
    } catch {
        try? Data(error.localizedDescription.utf8).write(to: failure, options: .atomic)
        throw error
    }
}

do {
    try apply()
} catch {
    fputs(error.localizedDescription + "\n", stderr)
    exit(1)
}
