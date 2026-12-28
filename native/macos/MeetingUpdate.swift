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

private struct Envelope: Decodable {
    let payload: Data
    let signature: Data
}

private struct Release: Decodable {
    let schema: Int
    let platform, arch, version, name, digest: String
    let size: UInt64
}

private func verifyManifest(_ args: [String]) throws -> Release {
    // RFC 8410 SubjectPublicKeyInfo header for Ed25519 with a 32-byte public key.
    let header = Data([0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00])
    guard args[2].utf8.count <= 16 * 1024, let der = Data(base64Encoded: args[3]),
          der.count == header.count + 32, der.starts(with: header) else {
        throw UpdateError("Invalid Mac update verification key or manifest size.")
    }
    let key = try Curve25519.Signing.PublicKey(rawRepresentation: der.dropFirst(header.count))
    let decoder = JSONDecoder()
    let envelope = try decoder.decode(Envelope.self, from: Data(args[2].utf8))
    guard envelope.signature.count == 64, key.isValidSignature(envelope.signature, for: envelope.payload) else {
        throw UpdateError("Mac update signature could not be verified.")
    }
    let release = try decoder.decode(Release.self, from: envelope.payload)
    guard release.schema == 1, release.platform == "darwin", release.arch == "arm64",
          release.version.wholeMatch(of: try Regex("[0-9]+[.][0-9]+[.][0-9]+")) != nil,
          release.version == args[4], release.name == "LocalMeetingNotes-macos-arm64-\(release.version).zip",
          release.size > 0, release.size <= 1024 * 1024 * 1024, release.size == UInt64(args[5]),
          release.digest.wholeMatch(of: try Regex("sha256:[0-9a-f]{64}")) != nil,
          release.digest == args[6] else {
        throw UpdateError("Signed Mac update metadata does not match the release.")
    }
    return release
}

private func apply() throws {
    let args = CommandLine.arguments
    let restart = args.count == 11 && args[1] == "--apply-and-restart"
    guard (args.count == 7 && args[1] == "--verify") || (args.count == 11 && args[1] == "--apply") || restart else {
        throw UpdateError("Invalid arguments for the Mac update worker.")
    }
    let release = try verifyManifest(args)
    if args[1] == "--verify" { return }
    guard let desktop = Int32(args[9]), desktop > 1, ["adhoc", "notarized"].contains(args[10]) else {
        throw UpdateError("Invalid update process or signing mode.")
    }
    let manager = FileManager.default
    let archive = URL(fileURLWithPath: args[7]).standardizedFileURL
    let updates = archive.deletingLastPathComponent()
    let executable = URL(fileURLWithPath: args[0]).standardizedFileURL
    let worker = executable.deletingLastPathComponent()
    guard worker.lastPathComponent.hasPrefix("mac-worker-"),
          worker.deletingLastPathComponent().path == updates.path else {
        throw UpdateError("Unexpected update worker directory.")
    }
    defer {
        try? manager.removeItem(at: executable)
        _ = rmdir(worker.path)
    }
    let marker = updates.appendingPathComponent("applying")
    let failure = updates.appendingPathComponent("update-error.txt")
    let bundle = URL(fileURLWithPath: args[8]).standardizedFileURL
    do {
        let parent = bundle.deletingLastPathComponent()
#if LMN_UPDATE_TEST
        let installDirectories = ProcessInfo.processInfo.environment["LMN_TEST_INSTALL_DIR"]
            .map { [URL(fileURLWithPath: $0).standardizedFileURL.path] } ?? []
#else
        let installDirectories = ["/Applications", manager.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path]
#endif
        let identifier = "com.localmeetingnotes.desktop"
        guard bundle.lastPathComponent == "Local Meeting Notes.app", installDirectories.contains(parent.path) else {
            throw UpdateError("The existing Mac app is outside a supported installation directory.")
        }
        let installed = try bundleInfo(bundle)
        guard installed["CFBundleIdentifier"] as? String == identifier,
              let current = installed["CFBundleShortVersionString"] as? String,
              current.wholeMatch(of: try Regex("[0-9]+[.][0-9]+[.][0-9]+")) != nil,
              current.compare(release.version, options: .numeric) == .orderedAscending else {
            throw UpdateError("The installed Mac app does not match the product or is already up to date.")
        }
        try Data(String(getpid()).utf8).write(to: marker, options: .atomic)
        defer { try? manager.removeItem(at: marker) }
        try waitForExit(desktop)
        let staging = parent.appendingPathComponent(".lmn-update-" + UUID().uuidString)
        try manager.createDirectory(at: staging, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
        defer { try? manager.removeItem(at: staging) }

        let snapshot = staging.appendingPathComponent("update.zip")
        try manager.copyItem(at: archive, to: snapshot)
        // The running app authenticated this digest with the release key. Recheck the exact file we unpack.
        try verifyArchive(snapshot, size: release.size, digest: String(release.digest.dropFirst(7)))
        try run("/usr/bin/ditto", ["-x", "-k", snapshot.path, staging.path])
        let candidate = staging.appendingPathComponent(bundle.lastPathComponent)
        let info = try bundleInfo(candidate)
        guard info["CFBundleIdentifier"] as? String == identifier,
              info["CFBundleShortVersionString"] as? String == release.version,
              info["CFBundleExecutable"] as? String == "Local Meeting Notes" else {
            throw UpdateError("The Mac app in the update does not match the installed product and expected version.")
        }
        try run("/usr/bin/codesign", ["--verify", "--strict", "--deep", candidate.path])
        if args[10] == "notarized" {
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
    // The scope above releases the startup guard before Launch Services opens the new bundle.
    if restart {
        do {
            try run("/usr/bin/open", [bundle.path])
        } catch {
            let message = "Update installed but restart failed: \(error.localizedDescription)"
            try? Data(message.utf8).write(to: failure, options: .atomic)
            throw UpdateError(message)
        }
    }
}

do {
    try apply()
} catch {
    fputs(error.localizedDescription + "\n", stderr)
    exit(1)
}
