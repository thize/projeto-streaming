import Foundation
import CryptoKit

// The caller supplies the trusted public key separately from the download.
struct Manifest: Codable {
    let schema: Int
    let product: String
    let channel: String
    let build: Int
    let expires: Int64
    let sha256: Data
}

enum UpdateError: Error { case rejected }

func require(_ valid: Bool) throws {
    if !valid { throw UpdateError.rejected }
}

func file(_ path: String, max: Int = 4096) throws -> Data {
    let handle = try FileHandle(forReadingFrom: URL(fileURLWithPath: path))
    defer { try? handle.close() }
    let data = try handle.read(upToCount: max + 1) ?? Data()
    try require(!data.isEmpty && data.count <= max)
    return data
}

func run() throws {
    let args = CommandLine.arguments
    try require(args.count == 6)
    let folder = URL(fileURLWithPath: args[2], isDirectory: true)
    let channel = args[3]
    try require(["beta", "stable"].contains(channel))
    let product = "local.stream.desktop"
    let manifest = folder.appendingPathComponent("Stream.json")
    let signature = folder.appendingPathComponent("Stream.sig")
    let archive = folder.appendingPathComponent("Stream-Mac.zip")
    let now = Int64(Date().timeIntervalSince1970)
    if args[1] == "sign" {
        guard let build = Int(args[4]), build > 0, let expires = Int64(args[5]), expires > now else {
            throw UpdateError.rejected
        }
        let key = try Curve25519.Signing.PrivateKey(rawRepresentation: FileHandle.standardInput.readDataToEndOfFile())
        let digest = SHA256.hash(data: try file(archive.path, max: 256 << 20))
        let info = Manifest(schema: 1, product: product, channel: channel, build: build,
                            expires: expires, sha256: Data(digest))
        let payload = try JSONEncoder().encode(info)
        try payload.write(to: manifest, options: .atomic)
        try key.signature(for: payload).write(to: signature, options: .atomic)
    } else if args[1] == "verify" {
        guard let current = Int(args[5]), current >= 0 else { throw UpdateError.rejected }
        let key = try Curve25519.Signing.PublicKey(rawRepresentation: file(args[4], max: 32))
        let data = try file(manifest.path)
        let sig = try file(signature.path, max: 64)
        try require(key.isValidSignature(sig, for: data))
        let info = try JSONDecoder().decode(Manifest.self, from: data)
        try require(info.schema == 1 && info.product == product && info.channel == channel)
        try require(info.expires > now && info.build > current)
        let digest = SHA256.hash(data: try file(archive.path, max: 256 << 20))
        try require(info.sha256 == Data(digest))
        print(info.build)
    } else { throw UpdateError.rejected }
}

do { try run() } catch {
    FileHandle.standardError.write(Data("Manifesto, chave ou pacote de atualização inválido.\n".utf8))
    exit(1)
}
