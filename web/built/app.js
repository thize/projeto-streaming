const $ = (id) => document.getElementById(id);
const input = (id) => $(id);
const button = (id) => $(id);
const screen = $("screen"), canvas = $("scene");
const fragment = new URLSearchParams(location.hash.slice(1));
const owner = fragment.has("host");
let token = fragment.get(owner ? "host" : "guest") || "";
history.replaceState(null, "", location.pathname);
const pause = (ms) => new Promise(r => setTimeout(r, ms));
function message(s) { $("message").textContent = s; }
function status(s) { $("status").textContent = s; }
function click(id, action) {
    $(id).onclick = async () => { try {
        await action();
    }
    catch {
        message("Não foi possível concluir a ação. Verifique a conexão e a permissão.");
    } };
}
async function api(op, id = "", sdp = "") {
    const r = await fetch("/api", { method: "POST", headers: { "Content-Type": "application/json", Authorization: "Bearer " + token }, body: JSON.stringify({ op, id, sdp }), signal: AbortSignal.timeout(6000) });
    if (!r.ok)
        throw Error("Acesso recusado");
    return r.json();
}
let source, audio;
let cursor = [.5, .5], ended = false, control = "", recipient = "", qrObject = "";
let generation = 0;
const peers = new Map();
function demo() {
    const ctx = canvas.getContext("2d");
    const render = (time) => {
        if (ended)
            return;
        ctx.fillStyle = "#101c29";
        ctx.fillRect(0, 0, 960, 540);
        for (let i = 0; i < 16; i++) {
            ctx.fillStyle = "hsl(" + (160 + i * 4) + " 60% 48%)";
            const h = 68 + 100 * (1 + Math.sin(i / 3 + time / 450));
            ctx.fillRect(70 + 52 * i, 405 - h, 34, h);
        }
        ctx.font = "bold 28px system-ui";
        ctx.fillStyle = "white";
        ctx.fillText("STREAM    /    " + Math.floor(time) + " ms", 70, 80);
        ctx.beginPath();
        ctx.arc(cursor[0] * 960, cursor[1] * 540, 16, 0, 2 * Math.PI);
        ctx.fill();
        requestAnimationFrame(render);
    };
    render(performance.now());
    const stream = canvas.captureStream(30);
    audio = new AudioContext();
    const oscillator = audio.createOscillator(), volume = audio.createGain(), sink = audio.createMediaStreamDestination();
    oscillator.frequency.value = 440;
    volume.gain.value = .025;
    oscillator.connect(volume).connect(sink);
    oscillator.start();
    stream.addTrack(sink.stream.getAudioTracks()[0]);
    return stream;
}
function start(stream) {
    source = stream;
    screen.srcObject = stream;
    stream.getVideoTracks()[0].onended = leave;
    button("invite").disabled = false;
    button("demo").disabled = button("share").disabled = true;
    status("Fonte pronta");
}
function leave() {
    if (ended)
        return;
    ended = true;
    for (const p of peers.values())
        p.close();
    source?.getTracks().forEach(t => t.stop());
    void audio?.close();
    screen.srcObject = null;
    for (const id of ["exchange", "owner", "guest"])
        $(id).hidden = true;
    if (qrObject)
        URL.revokeObjectURL(qrObject);
    clearContent();
    status("Encerrada");
    token = "";
}
function updateControl(id) {
    if (!owner || id && !peers.get(id)?.connected())
        return;
    control = "";
    generation++;
    for (const p of peers.values())
        p.send({ kind: "control", active: false, generation });
    if (id) {
        control = id;
        peers.get(id).send({ kind: "control", active: true, generation });
    }
    showPeers();
}
function allow(id) {
    const prior = recipient;
    recipient = "";
    clearContent();
    peers.get(prior)?.stopTransfer();
    peers.get(prior)?.send({ kind: "share", active: false });
    if (id && peers.get(id)?.connected()) {
        recipient = id;
        peers.get(id).send({ kind: "share", active: true });
    }
    $("exchange").hidden = !recipient;
    showPeers();
}
function showPeers() {
    if (!owner)
        return;
    const box = $("peers");
    box.replaceChildren();
    for (const p of peers.values()) {
        const div = document.createElement("div");
        div.className = "peer";
        const label = document.createElement("p");
        label.textContent = p.id.slice(0, 5) + " · " + (p.connected() ? (control === p.id ? "Controlando" : "Observador") : "Conectando");
        div.append(label);
        function add(name, fn, disabled = false) {
            const b = document.createElement("button");
            b.textContent = name;
            b.onclick = fn;
            b.disabled = disabled;
            div.append(b);
        }
        add(control === p.id ? "Retirar controle" : "Dar controle", () => updateControl(control === p.id ? "" : p.id), !p.connected());
        add(recipient === p.id ? "Bloquear envio" : "Autorizar envio", () => allow(recipient === p.id ? "" : p.id), !p.connected());
        add("Revogar", () => p.close());
        box.append(div);
    }
}
const limit = 4 * 1024 * 1024;
function validName(s) {
    return typeof s === "string" && s.length > 0 && s.length <= 120 && !/[\\/:*?"<>|\x00-\x1f\u202a-\u202e]/.test(s) && !/[. ]$/.test(s) && !/^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/i.test(s);
}
async function hash(b) {
    const digest = await crypto.subtle.digest("SHA-256", b);
    return Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, "0")).join("");
}
const link = $("download");
function clearContent() {
    if (link.hasAttribute("href"))
        URL.revokeObjectURL(link.href);
    link.removeAttribute("href");
    link.hidden = true;
    $("incoming").textContent = "";
    $("copy").hidden = true;
    input("file").value = "";
    input("text").value = "";
}
class Peer {
    id;
    pc;
    data;
    bulk;
    active = false;
    sending = false;
    closed = false;
    transfer;
    cancelVersion = 0;
    previous = "";
    constructor(id, ice) {
        this.id = id;
        this.pc = new RTCPeerConnection(ice);
        const pc = this.pc;
        peers.set(id, this);
        pc.onconnectionstatechange = () => {
            if (pc.connectionState === "failed" || pc.connectionState === "closed") {
                if (pc.connectionState === "failed")
                    message("ICE falhou. Verifique a VPN, UDP ou um servidor TURN.");
                this.close();
                return;
            }
            if (pc.connectionState === "disconnected" && owner) {
                if (control === id)
                    updateControl("");
                if (recipient === id)
                    allow("");
            }
        };
        pc.ontrack = e => { if (!owner) {
            screen.srcObject = e.streams[0];
            void screen.play().catch(() => message("Toque para reproduzir"));
        } };
        if (owner) {
            source.getTracks().forEach(track => pc.addTrack(track, source));
            this.bind(pc.createDataChannel("control"));
            this.bind(pc.createDataChannel("transfer"));
            const codecs = RTCRtpSender.getCapabilities("video")?.codecs || [];
            const h264 = codecs.filter(c => c.mimeType.toLowerCase() === "video/h264");
            for (const tr of pc.getTransceivers()) {
                if (tr.sender.track?.kind === "video" && h264.length && tr.setCodecPreferences)
                    tr.setCodecPreferences([...h264, ...codecs.filter(c => !h264.includes(c))]);
            }
        }
        else
            pc.ondatachannel = e => this.bind(e.channel);
    }
    bind(ch) {
        if (ch.label === "control") {
            this.data = ch;
            ch.onopen = () => { status("Conectado"); showPeers(); };
            ch.onclose = () => this.close();
            ch.onmessage = e => {
                if (typeof e.data !== "string" || e.data.length > 8192)
                    return;
                try {
                    const m = JSON.parse(e.data);
                    if (!owner && m.kind === "control" && Number.isSafeInteger(m.generation) && m.generation >= generation) {
                        generation = m.generation;
                        this.active = m.active === true;
                        $("rights").textContent = this.active ? "Controle ativo" : "Observador";
                    }
                    if (!owner && m.kind === "share") {
                        this.stopTransfer();
                        clearContent();
                        recipient = m.active === true ? this.id : "";
                        $("exchange").hidden = !recipient;
                    }
                    if (owner && m.kind === "point" && control === this.id && m.generation === generation && [m.x, m.y].every(n => Number.isFinite(n) && n >= 0 && n <= 1)) {
                        cursor = [m.x, m.y];
                        canvas.dataset.cursor = cursor.join(",");
                    }
                }
                catch {
                    return;
                }
            };
        }
        else if (ch.label === "transfer") {
            this.bulk = ch;
            ch.binaryType = "arraybuffer";
            ch.onmessage = e => { void this.receive(e.data).catch(() => this.stopTransfer()); };
        }
        else
            ch.close();
    }
    connected() { return !this.closed && this.data?.readyState === "open"; }
    send(o) { if (this.connected() && this.data.bufferedAmount < 32768)
        this.data.send(JSON.stringify(o)); }
    stopTransfer() { this.cancelVersion++; this.transfer = undefined; this.sending = false; }
    async receive(data) {
        if (this.id !== recipient || this.closed)
            return;
        if (typeof data === "string" && data.length < 16384) {
            const m = JSON.parse(data);
            if (m.kind === "abort") {
                this.stopTransfer();
                clearContent();
                return;
            }
            if (m.kind === "text" && typeof m.value === "string" && m.value.length <= 2048) {
                $("incoming").textContent = m.value;
                $("copy").hidden = false;
            }
            if (m.kind === "start" && validName(m.name) && Number.isInteger(m.size) && m.size > 0 && m.size <= limit && /^[a-f0-9]{64}$/.test(m.sha)) {
                this.transfer = { name: m.name, size: m.size, sha: m.sha, parts: [], received: 0 };
            }
            return;
        }
        const t = this.transfer;
        if (!t || !(data instanceof ArrayBuffer) || !data.byteLength || data.byteLength > 16384 || t.received + data.byteLength > t.size || t.parts.length >= 256) {
            this.transfer = undefined;
            return;
        }
        t.parts.push(data);
        t.received += data.byteLength;
        if (t.received === t.size) {
            const file = new Blob(t.parts, { type: "application/octet-stream" });
            const digest = await hash(await file.arrayBuffer());
            if (this.transfer !== t || recipient !== this.id || t.sha !== digest)
                return;
            if (link.hasAttribute("href"))
                URL.revokeObjectURL(link.href);
            link.href = URL.createObjectURL(file);
            link.download = t.name;
            link.textContent = "Salvar " + t.name;
            link.hidden = false;
            this.transfer = undefined;
        }
    }
    async sendFile(file) {
        const ch = this.bulk;
        if (!ch || ch.readyState !== "open" || this.sending || this.id !== recipient || !file || !validName(file.name) || !file.size || file.size > limit)
            throw Error();
        const version = this.cancelVersion;
        const valid = () => version === this.cancelVersion && this.id === recipient && ch.readyState === "open";
        this.sending = true;
        try {
            const buf = await file.arrayBuffer(), sha = await hash(buf);
            if (!valid())
                return;
            ch.send(JSON.stringify({ kind: "start", name: file.name, size: file.size, sha }));
            for (let i = 0; i < buf.byteLength; i += 16384) {
                while (valid() && ch.bufferedAmount > 65536)
                    await pause(20);
                if (!valid())
                    return;
                ch.send(buf.slice(i, i + 16384));
                await pause(16);
            }
            message("Arquivo enviado.");
        }
        finally {
            if (version === this.cancelVersion)
                this.sending = false;
        }
    }
    close() {
        if (this.closed)
            return;
        this.closed = true;
        this.stopTransfer();
        peers.delete(this.id);
        if (owner && !ended)
            void api("revoke", this.id).catch(() => { });
        if (control === this.id)
            updateControl("");
        if (recipient === this.id)
            allow("");
        this.pc.close();
        showPeers();
        if (!owner)
            leave();
    }
    async describe() {
        const pc = this.pc;
        await pc.setLocalDescription(owner ? await pc.createOffer() : await pc.createAnswer());
        for (let i = 0; i < 120 && pc.iceGatheringState !== "complete"; i++)
            await pause(50);
        if (!this.closed)
            await api(owner ? "offer" : "answer", this.id, pc.localDescription.sdp);
    }
    async metrics() {
        const report = await this.pc.getStats();
        let route = "ICE", metric = "", codec = "";
        report.forEach(item => {
            if (item.type === "candidate-pair" && item.state === "succeeded" && item.nominated) {
                const local = report.get(item.localCandidateId), remote = report.get(item.remoteCandidateId);
                route = [local?.candidateType, remote?.candidateType].includes("relay") ? "Relay" : "Direta";
                route += " · " + [local?.candidateType, remote?.candidateType, local?.protocol].filter(Boolean).join("/");
                if (item.currentRoundTripTime != null)
                    route += " · " + Math.round(item.currentRoundTripTime * 1000) + " ms RTT";
            }
            if (item.type === (owner ? "outbound-rtp" : "inbound-rtp") && item.kind === "video") {
                codec = report.get(item.codecId)?.mimeType || "";
                metric = (item.framesPerSecond || 0) + " fps · " + (item.framesDecoded ?? item.framesEncoded ?? 0) + " quadros";
            }
        });
        $("metrics").textContent = [route, codec, metric].filter(Boolean).join(" · ");
    }
}
async function run() {
    if (!token || !window.isSecureContext)
        throw Error();
    if (!window.RTCPeerConnection || !crypto.subtle || (owner && !HTMLCanvasElement.prototype.captureStream && !navigator.mediaDevices?.getDisplayMedia)) {
        status("Incompatível");
        message("Esta versão do navegador não oferece os recursos de mídia necessários.");
        return;
    }
    button("demo").disabled = !HTMLCanvasElement.prototype.captureStream;
    button("share").disabled = !navigator.mediaDevices?.getDisplayMedia;
    $("title").textContent = owner ? "Compartilhar sessão" : "Assistir à sessão";
    if (owner) {
        $("owner").hidden = false;
        status("Escolha a fonte");
        click("demo", () => start(demo()));
        click("share", async () => start(await navigator.mediaDevices.getDisplayMedia({ video: true, audio: true })));
        click("invite", async () => {
            const { qr, url } = await api("invite");
            if (qrObject)
                URL.revokeObjectURL(qrObject);
            qrObject = URL.createObjectURL(new Blob([qr], { type: "image/svg+xml" }));
            $("qr").src = qrObject;
            input("url").value = url;
            input("url").hidden = false;
            input("url").select();
            setTimeout(() => { if (input("url").value === url) {
                input("url").value = "";
                input("url").hidden = true;
                $("qr").removeAttribute("src");
                URL.revokeObjectURL(qrObject);
            } }, 120000);
            message("Compartilhe o link ou QR apenas com a pessoa convidada.");
        });
        while (!ended) {
            const { peers: list, ice } = await api("list");
            for (const p of peers.values())
                if (!list.some(x => x.id === p.id))
                    p.close();
            for (const item of list) {
                if (!item.claimed)
                    continue;
                const p = peers.get(item.id);
                if (!p && source) {
                    const next = new Peer(item.id, ice);
                    showPeers();
                    await next.describe();
                }
                else if (p && item.answer && !p.pc.remoteDescription)
                    await p.pc.setRemoteDescription({ type: "answer", sdp: item.answer });
            }
            await pause(700);
        }
    }
    else {
        const login = await api("join");
        token = login.token;
        $("guest").hidden = false;
        $("sound").hidden = false;
        status("Negociando mídia");
        const p = new Peer(login.id, login.ice);
        while (!ended) {
            const { offer } = await api("poll");
            if (offer && !p.pc.remoteDescription) {
                await p.pc.setRemoteDescription({ type: "offer", sdp: offer });
                await p.describe();
            }
            await pause(p.connected() ? 2000 : 350);
        }
    }
}
function point(x, y) {
    for (const p of peers.values())
        if (p.active) {
            cursor = [x, y].map(n => Math.max(0, Math.min(n, 1)));
            p.send({ kind: "point", generation, x: cursor[0], y: cursor[1] });
        }
}
screen.onpointerdown = e => { point(e.offsetX / screen.clientWidth, e.offsetY / screen.clientHeight); screen.focus(); };
screen.onkeydown = e => {
    const delta = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] };
    if (delta[e.key]) {
        e.preventDefault();
        const [dx, dy] = delta[e.key];
        point(cursor[0] + dx * .03, cursor[1] + dy * .03);
    }
};
click("sound", async () => { screen.muted = !screen.muted; await screen.play(); $("sound").textContent = screen.muted ? "Ouvir áudio" : "Silenciar"; });
click("full", () => document.fullscreenElement ? document.exitFullscreen() : screen.requestFullscreen());
click("leave", leave);
click("paste", async () => { input("text").value = (await navigator.clipboard.readText()).slice(0, 2048); });
click("copy", () => navigator.clipboard.writeText($("incoming").textContent || ""));
click("send", () => peers.get(recipient).bulk.send(JSON.stringify({ kind: "text", value: input("text").value.slice(0, 2048) })));
click("upload", () => peers.get(recipient).sendFile(input("file").files[0]));
click("cancel", () => { const p = peers.get(recipient); p.stopTransfer(); clearContent(); p.bulk.send(JSON.stringify({ kind: "abort" })); });
window.addEventListener("pagehide", leave);
setInterval(() => { for (const p of peers.values())
    if (p.connected())
        void p.metrics().catch(() => { }); }, 1000);
void run().catch(() => { leave(); status("Indisponível"); message("Verifique o convite, a conexão e o suporte a WebRTC."); });
export {};
