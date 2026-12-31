import Foundation

struct SyncRelay {
    private let origin: String
    static let limit = 8 * 1024 * 1024

    init() {
        origin = "https://sync.omacus.com"
    }

    #if DEBUG && targetEnvironment(simulator)
    init(loopback port: UInt16) {
        origin = "http://127.0.0.1:\(port)"
    }
    #endif

    func send(method: String, path: String, headers: [[String]], body: Data) throws -> (UInt16, Data) {
        guard ["GET", "PUT", "POST"].contains(method), path.hasPrefix("/v1/"),
              path.utf8.allSatisfy({ (48...57).contains($0) || (97...122).contains($0) || $0 == 47 }),
              let url = URL(string: origin + path), body.count <= Self.limit else {
            throw SyncFailure.invalid
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        if !body.isEmpty { request.httpBody = body }
        for pair in headers {
            guard pair.count == 2 else { throw SyncFailure.invalid }
            request.setValue(pair[1], forHTTPHeaderField: pair[0])
        }
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.timeoutIntervalForRequest = 10
        config.timeoutIntervalForResource = 20
        let receiver = Response()
        let session = URLSession(configuration: config, delegate: receiver, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        session.dataTask(with: request).resume()
        guard receiver.finished.wait(timeout: .now() + 21) == .success,
              let status = receiver.status else { throw SyncFailure.offline }
        return (status, receiver.data)
    }
}

private final class Response: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    let finished = DispatchSemaphore(value: 0)
    var status: UInt16?
    var data = Data()

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask,
                    didReceive response: URLResponse,
                    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        guard let http = response as? HTTPURLResponse, !(300...399).contains(http.statusCode),
              response.expectedContentLength <= SyncRelay.limit else {
            completionHandler(.cancel)
            return
        }
        status = UInt16(exactly: http.statusCode)
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive chunk: Data) {
        guard status != nil, chunk.count <= SyncRelay.limit - data.count else {
            status = nil
            dataTask.cancel()
            return
        }
        data.append(chunk)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if error != nil { status = nil }
        finished.signal()
    }
}
