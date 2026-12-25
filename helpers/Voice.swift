// PieCrustVoice.app: listens to the microphone and hands back words. Speech is recognised on this
// Mac. It writes no sound and no words to any file.
//
//   piecrust-voice --connect <socket> <locale>            record; words go to the socket
//   piecrust-voice --connect <socket> <locale> --install  let macOS fetch its speech model
//   piecrust-voice --file <audio file> [locale]           print what is said in a file
//
// The UI opens it through LaunchServices (crates/client/src/voice.rs), so that the permission for
// the microphone is asked for and kept for this app alone. To the socket go JSON lines: listening,
// partial, final, installed, or error with a code. From it comes "stop". When it closes, this ends.

import AVFoundation
import Foundation
import Speech

/// How long one recording may be. The UI holds the same limit.
let limit = Duration.seconds(60)

struct Failure: Error { let code: String }

/// The connection to the UI.
struct Link {
    let socket: Int32

    init?(path: String) {
        socket = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        guard socket >= 0, bytes.count < MemoryLayout.size(ofValue: address.sun_path) else {
            return nil
        }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: bytes) }
        let length = socklen_t(MemoryLayout<sockaddr_un>.size)
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(socket, $0, length)
            }
        }
        // Whoever asks gets the words, and with them the use of the permission for the microphone.
        // This keeps out other users, and code in the sandbox, which reaches no socket at all. It
        // does not keep out a program of this user outside the sandbox: one that listens, forks
        // and then becomes a UI of PieCrust passes, and no look at the peer can tell. Such a
        // program can borrow this helper, `limit` at a time, with the sign of macOS for the
        // microphone on.
        var user = uid_t()
        var group = gid_t()
        guard connected == 0, getpeereid(socket, &user, &group) == 0, user == getuid(),
            Link.isPieCrust(socket)
        else { return nil }
    }

    /// `piecrust` or `piecrust-gui`, beside this app or in the app that holds it.
    static func isPieCrust(_ socket: Int32) -> Bool {
        var pid = pid_t()
        var size = socklen_t(MemoryLayout<pid_t>.size)
        var path = [CChar](repeating: 0, count: 4096)
        guard getsockopt(socket, SOL_LOCAL, LOCAL_PEERPID, &pid, &size) == 0,
            proc_pidpath(pid, &path, UInt32(path.count)) > 0
        else { return false }
        let peer = URL(fileURLWithPath: String(cString: path)).resolvingSymlinksInPath()
        let folder = Bundle.main.bundleURL.resolvingSymlinksInPath().deletingLastPathComponent()
        let programs = folder.deletingLastPathComponent().appendingPathComponent("MacOS")
        return ["piecrust", "piecrust-gui"].contains(peer.lastPathComponent)
            && [folder.path, programs.path].contains(peer.deletingLastPathComponent().path)
    }

    func say(_ event: String, _ more: [String: String] = [:]) {
        let line = more.merging(["event": event]) { first, _ in first }
        guard var data = try? JSONSerialization.data(withJSONObject: line) else { return }
        data.append(0x0A)
        data.withUnsafeBytes { bytes in
            var sent = 0
            while sent < bytes.count {
                let wrote = write(socket, bytes.baseAddress! + sent, bytes.count - sent)
                if wrote <= 0 { exit(0) }
                sent += wrote
            }
        }
    }

    /// Calls `stop` when the UI says so. Ends the process, and with it the microphone, as soon as
    /// the UI is gone.
    func watch(stop: @escaping @Sendable () -> Void) {
        Thread.detachNewThread {
            var buffer = [UInt8](repeating: 0, count: 64)
            while read(socket, &buffer, buffer.count) > 0 { stop() }
            exit(0)
        }
    }
}

func transcriber(_ name: String, live: Bool) async throws -> (SpeechTranscriber, installed: Bool) {
    guard SpeechTranscriber.isAvailable,
        let locale = await SpeechTranscriber.supportedLocale(
            equivalentTo: Locale(identifier: name))
    else { throw Failure(code: "unsupported") }
    let installed = await SpeechTranscriber.installedLocales
        .contains { $0.identifier(.bcp47) == locale.identifier(.bcp47) }
    let module = SpeechTranscriber(
        locale: locale, transcriptionOptions: [],
        reportingOptions: live ? [.volatileResults] : [], attributeOptions: [])
    return (module, installed)
}

/// The buffer in the format that the analyzer takes.
func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter) -> AVAudioPCMBuffer? {
    let ratio = converter.outputFormat.sampleRate / buffer.format.sampleRate
    let frames = AVAudioFrameCount(Double(buffer.frameLength) * ratio) + 1
    guard let out = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: frames)
    else { return nil }
    var given = false
    var error: NSError?
    converter.convert(to: out, error: &error) { _, status in
        status.pointee = given ? .noDataNow : .haveData
        defer { given = true }
        return given ? nil : buffer
    }
    return error == nil ? out : nil
}

/// `stops` gets something when the recording is to end: the UI says so, or `stop` here.
func record(
    _ link: Link, locale: String, stops: AsyncStream<Void>,
    stop: AsyncStream<Void>.Continuation
) async throws {
    let (module, installed) = try await transcriber(locale, live: true)
    // Before the microphone: who has no model is not asked for it.
    guard installed else { throw Failure(code: "no_model") }

    guard await AVCaptureDevice.requestAccess(for: .audio) else {
        throw Failure(code: "mic_denied")
    }
    let engine = AVAudioEngine()
    let input = engine.inputNode
    let natural = input.outputFormat(forBus: 0)
    guard natural.sampleRate > 0, natural.channelCount > 0 else { throw Failure(code: "no_input") }
    guard
        let format = await SpeechAnalyzer.bestAvailableAudioFormat(
            compatibleWith: [module], considering: natural),
        let converter = AVAudioConverter(from: natural, to: format)
    else { throw Failure(code: "failed") }

    let (sound, feed) = AsyncStream.makeStream(of: AnalyzerInput.self)
    input.installTap(onBus: 0, bufferSize: 4096, format: natural) { buffer, _ in
        if let converted = convert(buffer, with: converter) {
            feed.yield(AnalyzerInput(buffer: converted))
        }
    }
    let analyzer = SpeechAnalyzer(modules: [module])
    let words = Task {
        var done = ""
        for try await result in module.results {
            let text = String(result.text.characters)
            if result.isFinal { done += text }
            link.say("partial", ["text": result.isFinal ? done : done + text])
        }
        return done
    }
    try await analyzer.start(inputSequence: sound)
    engine.prepare()
    try engine.start()
    link.say("listening")

    let timer = Task {
        try await Task.sleep(for: limit)
        stop.yield()
    }
    for await _ in stops { break }
    timer.cancel()
    engine.stop()
    input.removeTap(onBus: 0)
    feed.finish()
    try await analyzer.finalizeAndFinishThroughEndOfInput()
    link.say("final", ["text": try await words.value])
}

func install(_ link: Link, locale: String) async throws {
    let (module, _) = try await transcriber(locale, live: false)
    if let request = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
        try await request.downloadAndInstall()
    }
    link.say("installed")
}

/// For judging the recognition with a recording of one's own. Needs no permission.
func transcribe(_ path: String, locale: String) async throws -> String {
    let (module, installed) = try await transcriber(locale, live: false)
    guard installed else { throw Failure(code: "no_model") }
    let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
    let words = Task {
        var text = ""
        for try await result in module.results { text += String(result.text.characters) }
        return text
    }
    let analyzer = SpeechAnalyzer(modules: [module])
    if let end = try await analyzer.analyzeSequence(from: file) {
        try await analyzer.finalizeAndFinish(through: end)
    } else {
        await analyzer.cancelAndFinishNow()
    }
    return try await words.value
}

@main
struct Voice {
    static func main() async {
        let arguments = Array(CommandLine.arguments.dropFirst())
        switch arguments.first {
        case "--connect" where arguments.count >= 3:
            guard let link = Link(path: arguments[1]) else { exit(1) }
            let (stops, stop) = AsyncStream.makeStream(of: Void.self)
            // From here on, a UI that goes away takes this process and the microphone with it.
            link.watch { stop.yield() }
            do {
                if arguments.contains("--install") {
                    try await install(link, locale: arguments[2])
                } else {
                    try await record(link, locale: arguments[2], stops: stops, stop: stop)
                }
            } catch {
                link.say("error", ["code": (error as? Failure)?.code ?? "failed"])
            }
            // The UI closes when it has read, and `watch` then ends this. Going first could lose
            // the last line: the UI asks who is at the other end before it reads.
            while true { try? await Task.sleep(for: limit) }
        case "--file" where arguments.count >= 2:
            let locale = arguments.count > 2 ? arguments[2] : "ko-KR"
            do {
                print(try await transcribe(arguments[1], locale: locale))
            } catch {
                FileHandle.standardError.write(Data("piecrust-voice: \(error)\n".utf8))
                exit(1)
            }
        default:
            FileHandle.standardError.write(
                Data("usage: piecrust-voice --file <audio file> [locale]\n".utf8))
            exit(2)
        }
    }
}
