// JSON-RPC 2.0 client for clockblockd over its Unix socket (ADR 0029).
// Reads on a background thread; every callback runs on the main thread.

import Foundation

enum RPCError: Error, CustomStringConvertible {
    case daemon(code: Int, message: String)
    case disconnected

    var description: String {
        switch self {
        case .daemon(_, let m): return m
        case .disconnected: return "clockblockd is not running"
        }
    }
}

final class DaemonClient {
    let path: String
    var onConnected: (() -> Void)?
    var onDisconnected: (() -> Void)?
    var onNotification: ((String, Any) -> Void)?

    private var fd: Int32 = -1
    private var nextId = 1
    private var callbacks: [Int: (Result<Any, RPCError>) -> Void] = [:]
    private(set) var connected = false

    init(path: String) {
        self.path = path
    }

    func start() {
        Thread.detachNewThread { [weak self] in self?.loop() }
    }

    private func openSocket() -> Int32 {
        let s = socket(AF_UNIX, SOCK_STREAM, 0)
        guard s >= 0 else { return -1 }
        var one: Int32 = 1
        setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &one, socklen_t(MemoryLayout<Int32>.size))
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        let capacity = MemoryLayout.size(ofValue: addr.sun_path)
        guard bytes.count < capacity else { close(s); return -1 }
        withUnsafeMutableBytes(of: &addr.sun_path) { buf in
            for (i, b) in bytes.enumerated() { buf[i] = b }
            buf[bytes.count] = 0
        }
        let ok = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(s, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        if ok != 0 { close(s); return -1 }
        return s
    }

    private func loop() {
        while true {
            let s = openSocket()
            if s < 0 {
                Thread.sleep(forTimeInterval: 2)
                continue
            }
            DispatchQueue.main.sync {
                self.fd = s
                self.connected = true
                self.onConnected?()
            }
            var pending = Data()
            var buf = [UInt8](repeating: 0, count: 65536)
            while true {
                let n = read(s, &buf, buf.count)
                if n <= 0 { break }
                pending.append(contentsOf: buf[0..<n])
                while let nl = pending.firstIndex(of: 0x0A) {
                    let line = pending.subdata(in: pending.startIndex..<nl)
                    pending.removeSubrange(pending.startIndex...nl)
                    guard !line.isEmpty,
                          let obj = try? JSONSerialization.jsonObject(with: line) as? [String: Any]
                    else { continue }
                    DispatchQueue.main.async { self.dispatch(obj) }
                }
            }
            close(s)
            DispatchQueue.main.sync {
                self.fd = -1
                self.connected = false
                let cbs = self.callbacks
                self.callbacks = [:]
                for cb in cbs.values { cb(.failure(.disconnected)) }
                self.onDisconnected?()
            }
            Thread.sleep(forTimeInterval: 1)
        }
    }

    private func dispatch(_ obj: [String: Any]) {
        if let id = obj["id"] as? Int, let cb = callbacks.removeValue(forKey: id) {
            if let err = obj["error"] as? [String: Any] {
                cb(.failure(.daemon(code: err["code"] as? Int ?? -1,
                                    message: err["message"] as? String ?? "error")))
            } else {
                cb(.success(obj["result"] ?? NSNull()))
            }
        } else if let method = obj["method"] as? String {
            onNotification?(method, obj["params"] ?? NSNull())
        }
    }

    /// Main thread only.
    func call(_ method: String, _ params: [String: Any] = [:],
              _ cb: ((Result<Any, RPCError>) -> Void)? = nil) {
        guard fd >= 0 else { cb?(.failure(.disconnected)); return }
        let id = nextId
        nextId += 1
        let msg: [String: Any] = ["jsonrpc": "2.0", "id": id, "method": method, "params": params]
        guard var data = try? JSONSerialization.data(withJSONObject: msg) else { return }
        data.append(0x0A)
        if let cb = cb { callbacks[id] = cb }
        let fd = self.fd
        let written = data.withUnsafeBytes { raw -> Int in
            var off = 0
            while off < raw.count {
                let n = write(fd, raw.baseAddress!.advanced(by: off), raw.count - off)
                if n <= 0 { return -1 }
                off += n
            }
            return off
        }
        if written < 0, let cb = callbacks.removeValue(forKey: id) {
            cb(.failure(.disconnected))
        }
    }
}
