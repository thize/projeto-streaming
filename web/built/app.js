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
let viewingPaused = false;
let generation = 0;
const peers = new Map();
let relayBytes = 0;
function relayUsage(bytes) {
    relayBytes += bytes;
    const price = input("price").valueAsNumber, quota = input("quota").valueAsNumber;
    const cost = price > 0 && price <= 100000 ? " · R$ " + (price * relayBytes / 1e9).toFixed(3) : "";
    $("usage").textContent = (relayBytes / 1e6).toFixed(2) + " MB" + cost;
    return Number.isFinite(quota) && quota >= 1 && relayBytes >= quota * 1e6;
}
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
    // The user can leave or select a demo while the system picker is open.
    if (ended || source) {
        stream.getTracks().forEach(track => track.stop());
        return;
    }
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
    resetInput();
    for (const p of peers.values())
        p.close();
    source?.getTracks().forEach(t => t.stop());
    void audio?.close();
    screen.srcObject = null;
    $("resume").hidden = true;
    for (const id of ["exchange", "owner", "guest"])
        $(id).hidden = true;
    if (qrObject)
        URL.revokeObjectURL(qrObject);
    clearContent();
    status("Encerrada");
    token = "";
}
function pauseViewing() {
    if (owner || ended || !screen.srcObject)
        return;
    resetInput();
    viewingPaused = true;
    screen.pause();
    screen.muted = true;
    screen.blur();
    screen.hidden = true;
    $("sound").textContent = "Ouvir áudio";
    button("sound").disabled = button("full").disabled = true;
    $("resume").hidden = false;
    if (document.fullscreenElement === screen)
        void document.exitFullscreen().catch(() => { });
}
function updateControl(id) {
    if (!owner || id && !peers.get(id)?.connected())
        return;
    control = "";
    generation++;
    for (const p of peers.values())
        p.send({ kind: "control", active: false, generation });
    const next = peers.get(id);
    if (next?.connected() && next.send({ kind: "control", active: true, generation }))
        control = id;
    showPeers();
}
function allow(id) {
    const prior = peers.get(recipient);
    recipient = "";
    clearContent();
    prior?.grant(false);
    const next = peers.get(id);
    if (next?.connected() && next.grant(true))
        recipient = id;
    $("exchangeTitle").textContent = owner && recipient ? "Compartilhar com " + recipient.slice(0, 5) : "Compartilhar";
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
        add(recipient === p.id ? "Bloquear envio" : "Autorizar envio", () => allow(recipient === p.id ? "" : p.id), !p.connected() || p.bulk?.readyState !== "open");
        add("Revogar", () => p.close());
        box.append(div);
    }
}
const limit = 4 * 1024 * 1024;
function validName(s) {
    return typeof s === "string" && s.length > 0 && s.length <= 120 && !/[\\/:*?"<>|\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/.test(s) && !/[. ]$/.test(s) && !/^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/i.test(s);
}
async function hash(b) {
    const digest = await crypto.subtle.digest("SHA-256", b);
    return Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, "0")).join("");
}
const link = $("download");
const header = 12, chunk = 16384 - header, idle = 30000;
function progress(side, percent, text) {
    const bar = $(side + "Progress");
    bar.hidden = !percent;
    bar.value = Math.floor(percent);
    const label = $(side + "Status");
    if (label.textContent !== text)
        label.textContent = text;
}
function clearDownload() {
    if (link.hasAttribute("href"))
        URL.revokeObjectURL(link.href);
    link.removeAttribute("href");
    link.removeAttribute("download");
    link.textContent = "";
    link.hidden = true;
}
function clearContent(reason = "") {
    clearDownload();
    progress("send", 0, reason);
    progress("receive", 0, reason);
    $("incoming").textContent = "";
    $("copy").hidden = true;
    const old = input("file"), fresh = old.cloneNode();
    fresh.value = "";
    old.replaceWith(fresh);
    input("text").value = "";
    button("upload").disabled = false;
}
function validId(n) { return Number.isInteger(n) && n > 0 && n <= 0xffffffff; }
class Peer {
    id;
    pc;
    data;
    bulk;
    active = false;
    epoch = 0;
    outgoing = 0;
    incoming = 0;
    localCancel = 0;
    remoteCancel = 0;
    pending;
    sendTimer;
    receiveTimer;
    closed = false;
    transfer;
    cancelVersion = 0;
    previous = "";
    usage = new Map();
    relayOnly = false;
    negotiationTimer;
    disconnectTimer;
    constructor(id, ice) {
        this.id = id;
        this.relayOnly = ice.iceTransportPolicy === "relay";
        if (owner && ice.iceServers?.length)
            $("relay").hidden = false;
        this.pc = new RTCPeerConnection(ice);
        const pc = this.pc;
        peers.set(id, this);
        // Some engines remain in "new" indefinitely when no ICE pair is available.
        this.negotiationTimer = window.setTimeout(() => {
            if (this.closed || this.connected())
                return;
            this.close();
            if (!owner)
                status("Não foi possível conectar");
            message(this.relayOnly
                ? "Sem resposta do relay. Verifique o servidor TURN e solicite outro convite."
                : "A conexão não ficou pronta. Verifique a rede ou use um servidor TURN e gere outro convite.");
        }, 20000);
        pc.onconnectionstatechange = () => {
            if (this.closed)
                return;
            clearTimeout(this.disconnectTimer);
            if (pc.connectionState === "disconnected") {
                this.disconnectTimer = window.setTimeout(() => {
                    if (!this.closed && pc.connectionState === "disconnected")
                        this.close();
                }, 8000);
            }
            if (pc.connectionState === "failed" || pc.connectionState === "closed") {
                if (pc.connectionState === "failed")
                    message("ICE falhou. Verifique a VPN, UDP ou um servidor TURN.");
                this.close();
                return;
            }
            if (pc.connectionState === "disconnected" && !owner) {
                resetInput();
                status("Conexão interrompida");
            }
            else if (pc.connectionState === "connected" && !owner && this.connected())
                status("Conectado");
            if (pc.connectionState === "disconnected" && owner) {
                if (control === id)
                    updateControl("");
                if (recipient === id)
                    allow("");
                showPeers();
            }
            else if (pc.connectionState === "connected" && owner && this.connected()) {
                this.send({ kind: "control", active: control === id, generation });
                showPeers();
            }
        };
        pc.ontrack = e => {
            if (owner || ended)
                return;
            screen.srcObject = e.streams[0];
            if (document.hidden || viewingPaused)
                pauseViewing();
            else
                void screen.play().catch(() => { if (!viewingPaused && !ended)
                    message("Toque para reproduzir"); });
        };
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
        if (this.closed || (ch.label === "control" && this.data) || (ch.label === "transfer" && this.bulk)) {
            ch.close();
            return;
        }
        if (ch.label === "control") {
            this.data = ch;
            ch.onopen = () => { if (this.closed || ended)
                return; clearTimeout(this.negotiationTimer); status("Conectado"); showPeers(); };
            ch.onclose = () => this.close();
            ch.onerror = () => this.controlFailed();
            ch.onmessage = e => {
                if (this.closed || ended || typeof e.data !== "string" || e.data.length > 8192)
                    return;
                try {
                    const m = JSON.parse(e.data);
                    if (owner && m.kind === "leave") {
                        this.close();
                        return;
                    }
                    if (!owner && m.kind === "control" && Number.isSafeInteger(m.generation) && m.generation >= generation) {
                        resetInput();
                        generation = m.generation;
                        this.active = m.active === true;
                        $("rights").textContent = this.active ? "Controle ativo" : "Observador";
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
            ch.onopen = showPeers;
            ch.onclose = ch.onerror = () => this.close();
            ch.onmessage = e => { void this.receive(e.data).catch(() => this.close()); };
        }
        else
            ch.close();
    }
    connected() { return !this.closed && this.pc.connectionState !== "disconnected" && this.data?.readyState === "open"; }
    controlFailed() {
        if (this.closed)
            return;
        this.close();
        message("O canal de controle falhou. Gere um novo convite.");
    }
    send(o) {
        if (!this.connected())
            return false;
        try {
            if (this.data.bufferedAmount >= 32768) {
                // Only cursor samples can be dropped. A missed revocation leaves stale UI.
                if (owner)
                    this.controlFailed();
                return false;
            }
            this.data.send(JSON.stringify(o));
            return true;
        }
        catch {
            this.controlFailed();
            return false;
        }
    }
    grant(active) {
        this.stopTransfer();
        this.localCancel = this.remoteCancel = 0;
        if (this.bulk?.readyState !== "open" || this.closed)
            return false;
        try {
            this.bulk.send(JSON.stringify({ kind: "share", active, epoch: ++this.epoch }));
            return true;
        }
        catch {
            this.close();
            return false;
        }
    }
    authorized() { return !ended && this.connected() && recipient === this.id && this.bulk?.readyState === "open"; }
    post(o) {
        if (!this.authorized())
            return;
        try {
            this.bulk.send(JSON.stringify({ ...o, epoch: this.epoch, seen: this.remoteCancel }));
        }
        catch {
            this.close();
        }
    }
    stopTransfer() {
        clearTimeout(this.sendTimer);
        clearTimeout(this.receiveTimer);
        this.cancelVersion++;
        this.transfer = undefined;
        this.pending = undefined;
    }
    cancel(local) {
        this.stopTransfer();
        clearContent("Transferência cancelada.");
        if (local)
            this.post({ kind: "abort", sequence: ++this.localCancel });
    }
    finishSend(ok) {
        clearTimeout(this.sendTimer);
        this.pending = undefined;
        button("upload").disabled = false;
        progress("send", ok ? 100 : 0, ok ? "Arquivo verificado no destino." : "Falha de integridade ou tempo de envio esgotado.");
    }
    reject(id) {
        clearTimeout(this.receiveTimer);
        this.transfer = undefined;
        progress("receive", 0, "Falha de integridade ou tempo de recebimento esgotado.");
        this.post({ kind: "reject", id });
    }
    watch(t) {
        clearTimeout(this.receiveTimer);
        this.receiveTimer = window.setTimeout(() => { if (this.transfer === t)
            this.reject(t.id); }, idle);
    }
    async receive(data) {
        if (ended || this.closed)
            return;
        if (typeof data === "string") {
            if (data.length > 16384)
                return;
            const m = JSON.parse(data);
            if (!owner && m.kind === "share" && validId(m.epoch) && m.epoch > this.epoch) {
                this.stopTransfer();
                clearContent();
                this.epoch = m.epoch;
                this.localCancel = this.remoteCancel = 0;
                recipient = m.active === true ? this.id : "";
                $("exchange").hidden = !recipient;
                return;
            }
            if (!this.authorized() || m.epoch !== this.epoch)
                return;
            // Cancel is a barrier on the ordered channel, including for crossed sends.
            if (m.kind === "abort" && m.sequence === this.remoteCancel + 1) {
                this.remoteCancel = m.sequence;
                this.cancel(false);
                return;
            }
            if (m.seen !== this.localCancel)
                return;
            if (m.kind === "text" && typeof m.value === "string" && m.value.length <= 2048) {
                $("incoming").textContent = m.value;
                $("copy").hidden = false;
            }
            if (!validId(m.id))
                return;
            if (this.pending?.id === m.id) {
                if (m.kind === "reject")
                    this.finishSend(false);
                if (m.kind === "verified" && this.pending?.sha)
                    this.finishSend(this.pending.sha === m.sha);
            }
            if (m.kind === "start" && m.id > this.incoming) {
                this.incoming = m.id;
                clearDownload();
                if (!validName(m.name) || !Number.isInteger(m.size) || m.size <= 0 || m.size > limit || typeof m.sha !== "string" || !/^[a-f0-9]{64}$/.test(m.sha))
                    return this.reject(m.id);
                this.transfer = { id: m.id, name: m.name, size: m.size, sha: m.sha, parts: [], received: 0 };
                this.watch(this.transfer);
                progress("receive", 0, "Recebendo arquivo…");
            }
            return;
        }
        const t = this.transfer;
        if (!this.authorized() || !t)
            return;
        if (!(data instanceof ArrayBuffer) || data.byteLength <= header)
            return this.reject(t.id);
        const view = new DataView(data);
        if (view.getUint32(0) !== this.epoch || view.getUint32(4) !== t.id)
            return;
        if (view.getUint32(8) !== t.received || data.byteLength - header !== Math.min(chunk, t.size - t.received))
            return this.reject(t.id);
        t.parts.push(data.slice(header));
        t.received += data.byteLength - header;
        this.watch(t);
        progress("receive", Math.min(99, t.received * 100 / t.size), "Recebendo arquivo…");
        if (t.received !== t.size)
            return;
        const file = new Blob(t.parts, { type: "application/octet-stream" });
        const digest = await hash(await file.arrayBuffer());
        if (this.transfer !== t || !this.authorized())
            return;
        if (t.sha !== digest)
            return this.reject(t.id);
        clearTimeout(this.receiveTimer);
        this.transfer = undefined;
        link.href = URL.createObjectURL(file);
        link.download = t.name;
        link.textContent = "Salvar " + t.name;
        link.hidden = false;
        progress("receive", 100, "Arquivo verificado. Pronto para salvar.");
        this.post({ kind: "verified", id: t.id, sha: digest });
    }
    async sendFile(file) {
        const ch = this.bulk;
        if (!ch || !this.authorized() || this.pending)
            return;
        if (!file || !validName(file.name) || !file.size || file.size > limit) {
            progress("send", 0, "Arquivo inválido. Escolha um arquivo não vazio de até 4 MiB.");
            throw Error();
        }
        const id = ++this.outgoing;
        const valid = () => this.pending?.id === id && this.authorized();
        const watch = () => {
            clearTimeout(this.sendTimer);
            this.sendTimer = window.setTimeout(() => { if (valid())
                this.finishSend(false); }, idle);
        };
        this.pending = { id };
        button("upload").disabled = true;
        watch();
        progress("send", 0, "Preparando arquivo…");
        try {
            const buf = await file.arrayBuffer(), sha = await hash(buf);
            if (!valid())
                return;
            this.post({ kind: "start", id, name: file.name, size: file.size, sha });
            for (let i = 0; i < buf.byteLength; i += chunk) {
                while (valid() && ch.bufferedAmount > 65536)
                    await pause(20);
                if (!valid())
                    return;
                const length = Math.min(chunk, buf.byteLength - i);
                const packet = new ArrayBuffer(header + length), view = new DataView(packet);
                view.setUint32(0, this.epoch);
                view.setUint32(4, id);
                view.setUint32(8, i);
                new Uint8Array(packet, header).set(new Uint8Array(buf, i, length));
                ch.send(packet);
                watch();
                if (i + length === buf.byteLength) {
                    this.pending.sha = sha;
                    progress("send", 99, "Aguardando verificação no destino…");
                    return;
                }
                progress("send", Math.min(99, (i + length) * 100 / file.size), "Enviando arquivo…");
                await pause(16);
            }
        }
        catch {
            if (valid())
                this.finishSend(false);
        }
    }
    close() {
        if (this.closed)
            return;
        clearTimeout(this.negotiationTimer);
        clearTimeout(this.disconnectTimer);
        this.closed = true;
        this.stopTransfer();
        peers.delete(this.id);
        if (owner)
            void revokePeer(this.id);
        if (control === this.id)
            updateControl("");
        if (recipient === this.id)
            allow("");
        // Best-effort departure notice. Only the sending peer can be removed.
        if (!owner && this.data?.readyState === "open") {
            try {
                this.data.send(JSON.stringify({ kind: "leave" }));
            }
            catch { /* already broken */ }
        }
        // Some engines leave the remote channels open after a bare PC close.
        this.data?.close();
        this.bulk?.close();
        this.pc.close();
        showPeers();
        this.active = false;
        if (!owner) {
            $("rights").textContent = "Observador";
            leave();
        }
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
        if (this.closed)
            return;
        let route = this.relayOnly ? "Relay" : "ICE", metric = "", codec = "", selected = "";
        report.forEach(item => {
            if (item.type === "transport" && item.selectedCandidatePairId)
                selected = item.selectedCandidatePairId;
        });
        let relayed = this.relayOnly, pairBytes = 0, transportBytes = 0, payloadBytes = 0;
        const delta = (item) => {
            const total = (item.bytesSent || 0) + (item.bytesReceived || 0);
            const last = this.usage.get(item.id) || 0;
            this.usage.set(item.id, total);
            return Math.max(0, total - last);
        };
        report.forEach(item => {
            if (item.type === "candidate-pair" && item.state === "succeeded" && (selected ? item.id === selected : item.nominated)) {
                const local = report.get(item.localCandidateId), remote = report.get(item.remoteCandidateId);
                relayed = this.relayOnly || [local?.candidateType, remote?.candidateType].includes("relay");
                route = relayed ? "Relay" : "Direta";
                route += " · " + [local?.candidateType, remote?.candidateType, local?.protocol].filter(Boolean).join("/");
                if (item.currentRoundTripTime != null)
                    route += " · " + Math.round(item.currentRoundTripTime * 1000) + " ms RTT";
                if (owner)
                    pairBytes += delta(item);
            }
            // Firefox may omit transport counters. Track each layer separately
            // so RTP and data are never added to the same bytes counted by ICE.
            if (owner && item.type === "transport")
                transportBytes += delta(item);
            if (owner && ["inbound-rtp", "outbound-rtp", "data-channel"].includes(item.type))
                payloadBytes += delta(item);
            if (item.type === (owner ? "outbound-rtp" : "inbound-rtp") && item.kind === "video") {
                codec = report.get(item.codecId)?.mimeType || "";
                metric = (item.framesPerSecond || 0) + " fps · " + (item.framesDecoded ?? item.framesEncoded ?? 0) + " quadros";
            }
        });
        const added = transportBytes || pairBytes || payloadBytes;
        if (owner && relayed && relayUsage(added)) {
            this.close();
            message("Limite de TURN atingido. Conexão por relay encerrada.");
            return;
        }
        $("metrics").textContent = [route, codec, metric].filter(Boolean).join(" · ");
    }
}
// A list fetched before revocation can arrive even after the server confirms it.
// Keep the ID blocked for this page, including while another peer negotiates.
const revokedPeers = new Set();
async function revokePeer(id) {
    if (revokedPeers.has(id))
        return;
    revokedPeers.add(id);
    let delay = 1000;
    do {
        try {
            await api("revoke", id);
            return;
        }
        catch {
            if (ended)
                return;
            if (delay === 1000)
                message("Convidado bloqueado neste aparelho. Tentando confirmar a revogação no servidor.");
            await pause(delay);
            delay = Math.min(delay * 2, 30000);
        }
    } while (!ended);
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
            if (ended)
                return;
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
            if (ended)
                return;
            for (const p of peers.values())
                if (!list.some(x => x.id === p.id))
                    p.close();
            for (const item of list) {
                if (ended)
                    return;
                if (!item.claimed || revokedPeers.has(item.id))
                    continue;
                let p = peers.get(item.id);
                try {
                    if (!p && source) {
                        p = new Peer(item.id, ice);
                        showPeers();
                        await p.describe();
                    }
                    else if (p && item.answer && !p.pc.remoteDescription) {
                        await p.pc.setRemoteDescription({ type: "answer", sdp: item.answer });
                    }
                }
                catch {
                    if (ended || revokedPeers.has(item.id))
                        continue;
                    p ??= peers.get(item.id);
                    if (p)
                        p.close();
                    else
                        void revokePeer(item.id);
                    message("Não foi possível conectar este convidado. Confira a rede e gere outro convite.");
                }
            }
            await pause(700);
        }
    }
    else {
        const login = await api("join");
        if (ended)
            return;
        token = login.token;
        $("guest").hidden = false;
        $("sound").hidden = false;
        status("Negociando mídia");
        const p = new Peer(login.id, login.ice);
        while (!ended) {
            const { offer } = await api("poll");
            if (p.closed)
                return;
            if (offer && !p.pc.remoteDescription) {
                await p.pc.setRemoteDescription({ type: "offer", sdp: offer });
                await p.describe();
            }
            await pause(p.connected() ? 2000 : 350);
        }
    }
}
let drag;
function resetInput() {
    const id = drag;
    drag = undefined;
    if (id !== undefined && screen.hasPointerCapture(id))
        screen.releasePointerCapture(id);
}
function controller() {
    if (owner || ended || viewingPaused || document.hidden)
        return;
    for (const p of peers.values()) {
        if (p.active && p.connected())
            return p;
    }
}
function point(x, y) {
    const peer = controller();
    if (!peer || !Number.isFinite(x) || !Number.isFinite(y))
        return false;
    const next = [x, y].map(n => Math.max(0, Math.min(n, 1)));
    if (!peer.send({ kind: "point", generation, x: next[0], y: next[1] }))
        return false;
    cursor = next;
    return true;
}
function pointInVideo(e) {
    const rect = screen.getBoundingClientRect();
    if (!screen.videoWidth || !screen.videoHeight || !rect.width || !rect.height)
        return false;
    const scale = Math.min(rect.width / screen.videoWidth, rect.height / screen.videoHeight);
    const w = screen.videoWidth * scale, h = screen.videoHeight * scale;
    const x = (e.clientX - rect.left - (rect.width - w) / 2) / w;
    const y = (e.clientY - rect.top - (rect.height - h) / 2) / h;
    return x >= 0 && x <= 1 && y >= 0 && y <= 1 && point(x, y);
}
screen.onpointerdown = e => {
    if (drag !== undefined || !e.isPrimary || e.button !== 0 || !pointInVideo(e))
        return;
    screen.focus({ preventScroll: true });
    drag = e.pointerId;
    try {
        screen.setPointerCapture(drag);
    }
    catch {
        resetInput();
    }
};
screen.onpointermove = e => {
    if (drag !== e.pointerId)
        return;
    if (!(e.buttons & 1)) {
        resetInput();
        return;
    }
    pointInVideo(e);
};
screen.onpointerup = screen.onpointercancel = screen.onlostpointercapture = e => {
    if (drag === e.pointerId)
        resetInput();
};
screen.onblur = resetInput;
window.addEventListener("blur", () => { resetInput(); screen.blur(); });
screen.onkeydown = e => {
    if (document.activeElement !== screen || e.altKey || e.ctrlKey || e.metaKey || e.isComposing)
        return;
    const delta = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] };
    if (Object.hasOwn(delta, e.key) && controller()) {
        e.preventDefault();
        const [dx, dy] = delta[e.key];
        point(cursor[0] + dx * .03, cursor[1] + dy * .03);
    }
};
click("resume", async () => {
    if (ended || document.hidden || !viewingPaused)
        return;
    viewingPaused = false;
    try {
        await screen.play();
    }
    catch (e) {
        pauseViewing();
        if (!document.hidden && !ended)
            throw e;
        return;
    }
    if (viewingPaused || ended)
        return;
    screen.hidden = false;
    button("sound").disabled = button("full").disabled = false;
    screen.focus();
    $("resume").hidden = true;
});
click("sound", async () => { if (viewingPaused || document.hidden)
    return; screen.muted = !screen.muted; await screen.play(); $("sound").textContent = screen.muted ? "Ouvir áudio" : "Silenciar"; });
click("full", () => document.fullscreenElement ? document.exitFullscreen() : screen.requestFullscreen());
click("leave", leave);
click("paste", async () => {
    const peer = peers.get(recipient);
    if (!peer?.authorized())
        return;
    const version = peer.cancelVersion;
    try {
        const text = await navigator.clipboard.readText();
        if (peer.authorized() && version === peer.cancelVersion)
            input("text").value = text.slice(0, 2048);
    }
    catch {
        if (peer.authorized() && version === peer.cancelVersion)
            message("Cole o texto manualmente no campo de envio.");
    }
});
click("copy", () => { if (peers.get(recipient)?.authorized())
    return navigator.clipboard.writeText($("incoming").textContent || ""); });
click("send", () => peers.get(recipient)?.post({ kind: "text", value: input("text").value.slice(0, 2048) }));
click("upload", () => peers.get(recipient)?.sendFile(input("file").files[0]));
click("cancel", () => peers.get(recipient)?.cancel(true));
window.addEventListener("pagehide", leave);
document.addEventListener("visibilitychange", () => { if (document.hidden)
    pauseViewing(); });
setInterval(() => { for (const p of peers.values())
    if (p.connected())
        void p.metrics().catch(() => { }); }, 1000);
void run().catch(() => { if (ended)
    return; leave(); status("Indisponível"); message("Verifique o convite, a conexão e o suporte a WebRTC."); });
export {};
