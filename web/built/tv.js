var _a, _b, _c, _d, _e, _f, _g, _h;
// Guest client for TV browsers, used with a remote control. It stands alone on purpose: the oldest
// target is Chromium 68, so no runtime API newer than that is called here.
const $ = (id) => document.getElementById(id);
const video = $("screen");
const pause = (ms) => new Promise(r => setTimeout(r, ms));
let view = "pairing";
const tv = window;
function show(next) {
    view = next;
    for (const id of ["pairing", "wait", "video", "error"])
        $(id).hidden = id !== next;
    $("theme").hidden = next === "video";
    if (next !== "video") {
        for (const id of ["bar", "paused", "confirm", "note"])
            $(id).hidden = true;
    }
    focusFirst();
}
// Theme: follows the system until the viewer picks one.
const themes = ["system", "light", "dark"], themeNames = ["Sistema", "Claro", "Escuro"];
let theme = 0;
function applyTheme() {
    if (theme === 0)
        document.documentElement.removeAttribute("data-theme");
    else
        document.documentElement.setAttribute("data-theme", themes[theme]);
    $("theme").textContent = "Tema: " + themeNames[theme];
}
try {
    theme = Math.max(0, themes.indexOf(localStorage.getItem("stream-theme") || ""));
}
catch ( /* storage disabled */_j) { /* storage disabled */ }
applyTheme();
// Spatial focus over whatever layer is on top.
function topLayer() {
    for (const id of ["confirm", "diag", "paused"])
        if (!$(id).hidden)
            return $(id);
    return $(view);
}
function focusables() {
    const layer = topLayer();
    const list = Array.from(layer.querySelectorAll("button,[data-scroll]"));
    if (layer === $(view) && view !== "video")
        list.push($("theme"));
    return list.filter(el => el.getClientRects().length > 0 && !el.disabled);
}
function focusFirst() {
    var _a;
    const list = focusables();
    if (list.length)
        list[0].focus();
    else
        (_a = document.activeElement) === null || _a === void 0 ? void 0 : _a.blur();
}
function move(dir) {
    const list = focusables();
    const current = document.activeElement;
    if (!current || list.indexOf(current) < 0) {
        focusFirst();
        return;
    }
    // A long report scrolls before the focus leaves it.
    if (current.hasAttribute("data-scroll") && (dir === "up" || dir === "down")) {
        const before = current.scrollTop;
        current.scrollTop += (dir === "up" ? -1 : 1) * current.clientHeight * .6;
        if (current.scrollTop !== before)
            return;
    }
    const horizontal = dir === "left" || dir === "right", sign = dir === "left" || dir === "up" ? -1 : 1;
    const center = (el) => { const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; };
    const from = center(current);
    let best, bestScore = Infinity;
    for (const el of list) {
        if (el === current)
            continue;
        const to = center(el);
        const along = ((horizontal ? to[0] - from[0] : to[1] - from[1])) * sign;
        if (along <= 1)
            continue;
        const score = along + 2 * Math.abs(horizontal ? to[1] - from[1] : to[0] - from[0]);
        if (score < bestScore) {
            bestScore = score;
            best = el;
        }
    }
    best === null || best === void 0 ? void 0 : best.focus();
}
async function post(path, bearer, body) {
    const headers = { "Content-Type": "application/json" };
    if (bearer)
        headers.Authorization = "Bearer " + bearer;
    const abort = new AbortController();
    const timer = setTimeout(() => abort.abort(), 6000);
    try {
        // The page is served with no-referrer, and Chromium 69 then sends "Origin: null", which the room refuses.
        const r = await fetch(path, { method: "POST", referrerPolicy: "same-origin", headers, body: body ? JSON.stringify(body) : undefined, signal: abort.signal });
        if (!r.ok)
            throw Object.assign(Error("request refused"), { status: r.status });
        return await r.json();
    }
    finally {
        clearTimeout(timer);
    }
}
// Pairing: show a code and wait for the owner to type it on the computer.
let pairRun = 0;
async function pair(note = "") {
    const run = ++pairRun;
    show("pairing");
    $("pair-message").textContent = note;
    while (run === pairRun) {
        $("code").textContent = "····-····";
        $("countdown").textContent = "Pedindo um código…";
        try {
            const { code, secret, expires } = await post("/tv/start", "", {});
            if (run !== pairRun)
                return;
            const end = Date.now() + expires * 1000;
            $("code").textContent = code.slice(0, 4) + "-" + code.slice(4);
            // The owner may type the code in its last second, so one more question goes out after the end.
            for (let last = false; run === pairRun && !last;) {
                $("countdown").textContent = "O código vale por mais " + Math.max(0, Math.ceil((end - Date.now()) / 1000)) + " s";
                await pause(1000);
                if (run !== pairRun)
                    return;
                last = Date.now() >= end;
                try {
                    const { token } = await post("/tv/poll", secret);
                    if (run !== pairRun)
                        return;
                    if (token) {
                        void connect(token);
                        return;
                    }
                    $("pair-message").textContent = note;
                }
                catch (e) {
                    if (run !== pairRun)
                        return;
                    if (e.status === 401)
                        throw e;
                    // The code on screen is still good: a network failure does not replace it.
                    $("pair-message").textContent = "Sem contato com o computador. Tentando de novo…";
                }
            }
        }
        catch (e) {
            if (run !== pairRun)
                return;
            if (e.status === 401)
                continue;
            $("pair-message").textContent = "Sem contato com o computador. Tentando de novo…";
            await pause(5000);
            if (run === pairRun)
                $("pair-message").textContent = note;
        }
    }
}
let session;
let paused = false, pointerMode = false, soundTried = false;
let cursor = [.5, .5];
function connected(s = session) {
    return !!s && !s.closed && !!s.data && s.data.readyState === "open" && s.pc.connectionState !== "disconnected" && s.pc.iceConnectionState !== "disconnected";
}
function controller() {
    return !paused && !document.hidden && connected() && session.active ? session : undefined;
}
function send(s, message) {
    if (!connected(s) || s.data.bufferedAmount >= 32768)
        return false;
    try {
        s.data.send(JSON.stringify(message));
        return true;
    }
    catch (_a) {
        return false;
    }
}
function end() {
    var _a, _b, _c;
    const s = session;
    if (!s)
        return;
    neutralizeGamepads();
    s.closed = true;
    session = undefined;
    clearTimeout(s.negotiation);
    clearTimeout(s.drop);
    // Best-effort departure notice so the owner does not wait for ICE to time out.
    if (((_a = s.data) === null || _a === void 0 ? void 0 : _a.readyState) === "open") {
        try {
            s.data.send(JSON.stringify({ kind: "leave" }));
        }
        catch ( /* already broken */_d) { /* already broken */ }
    }
    (_b = s.data) === null || _b === void 0 ? void 0 : _b.close();
    (_c = s.pc) === null || _c === void 0 ? void 0 : _c.close();
    video.srcObject = null;
    video.muted = true;
    paused = pointerMode = soundTried = false;
    clearTimeout(barTimer);
    clearTimeout(noteTimer);
    stats = {};
    updateButtons();
}
function fail(s, text) {
    if (s !== session)
        return;
    end();
    closeDiag();
    $("error-text").textContent = text;
    show("error");
}
const lost = "A conexão com o computador terminou. Confira a rede e conecte de novo.";
async function connect(invite) {
    pairRun++;
    end();
    const s = { token: "", closed: false, active: false, generation: 0 };
    session = s;
    cursor = [.5, .5];
    closeDiag();
    show("wait");
    s.negotiation = window.setTimeout(() => fail(s, "A conexão não ficou pronta. Confira a rede ou configure um servidor TURN."), 20000);
    try {
        const login = await post("/api", invite, { op: "join" });
        if (s.closed)
            return;
        s.token = login.token;
        const pc = s.pc = new RTCPeerConnection(login.ice);
        // Before Chromium 72 only the ICE state exists.
        const changed = () => {
            if (s.closed)
                return;
            const state = pc.connectionState || pc.iceConnectionState;
            clearTimeout(s.drop);
            if (state === "failed" || state === "closed")
                fail(s, lost);
            else if (state === "disconnected") {
                neutralizeGamepads();
                note("Conexão interrompida…");
                s.drop = window.setTimeout(() => fail(s, lost), 8000);
            }
            else
                syncGamepads();
        };
        pc.onconnectionstatechange = changed;
        pc.oniceconnectionstatechange = changed;
        pc.ontrack = e => {
            if (s.closed)
                return;
            video.srcObject = e.streams[0];
            if (document.hidden)
                pauseVideo();
            else
                void video.play().catch(() => { });
        };
        pc.ondatachannel = e => bind(s, e.channel);
        // Chromium 69 hands out an empty description object before any offer, so keep our own mark.
        let answered = false;
        while (!s.closed) {
            // Only a refusal ends the session. A failed request says nothing about the picture, which has its
            // own connection, and before that connection the 20 second limit still counts.
            const { offer } = await post("/api", s.token, { op: "poll" }).catch(e => {
                const status = e.status;
                if (status && status < 500)
                    throw e;
                return { offer: null };
            });
            if (s.closed)
                return;
            if (offer && !answered) {
                answered = true;
                // Chromium before 71 cannot parse this optional line of current offers.
                await pc.setRemoteDescription({ type: "offer", sdp: offer })
                    .catch(() => pc.setRemoteDescription({ type: "offer", sdp: offer.replace(/a=extmap-allow-mixed\r\n/g, "") }));
                await pc.setLocalDescription(await pc.createAnswer());
                // No trickle: the room carries one complete answer.
                for (let i = 0; i < 120 && pc.iceGatheringState !== "complete"; i++)
                    await pause(50);
                if (s.closed)
                    return;
                await post("/api", s.token, { op: "answer", sdp: pc.localDescription.sdp });
            }
            await pause(connected(s) ? 2000 : 350);
        }
    }
    catch (_a) {
        fail(s, "Não foi possível entrar na sala. O convite pode ter vencido ou sido removido no computador.");
    }
}
function bind(s, channel) {
    // File and text transfer is not offered on a TV; the channel stays open and ignored.
    if (channel.label === "transfer")
        return;
    if (channel.label !== "control" || s.data) {
        channel.close();
        return;
    }
    s.data = channel;
    channel.onopen = () => { if (!s.closed) {
        clearTimeout(s.negotiation);
        updateButtons();
    } };
    channel.onclose = channel.onerror = () => fail(s, "A sessão foi encerrada pelo computador.");
    channel.onmessage = e => {
        if (s.closed || typeof e.data !== "string" || e.data.length > 8192)
            return;
        try {
            const m = JSON.parse(e.data);
            if (m.kind === "control" && Number.isSafeInteger(m.generation) && m.generation >= s.generation) {
                neutralizeGamepads();
                const before = s.active;
                s.generation = m.generation;
                s.active = m.active === true;
                if (!s.active)
                    pointerMode = false;
                updateButtons();
                if (before !== s.active)
                    note(s.active ? "Controle liberado" : "Controle retirado");
                syncGamepads();
            }
            if (m.kind === "rumble" && controller() === s && m.generation === s.generation &&
                Number.isInteger(m.slot) && m.slot >= 0 && m.slot <= 3 &&
                Number.isInteger(m.large) && m.large >= 0 && m.large <= 255 &&
                Number.isInteger(m.small) && m.small >= 0 && m.small <= 255) {
                rumble(m.slot, m.large, m.small);
            }
        }
        catch (_a) {
            return;
        }
    };
}
video.onplaying = () => { if (session && view === "wait") {
    show("video");
    note("Aperte OK para abrir as opções e ligar o som");
} };
window.addEventListener("pagehide", end);
// Video screen controls.
let barTimer, noteTimer;
function note(text) {
    clearTimeout(noteTimer);
    $("note-text").textContent = text;
    $("note").hidden = view !== "video";
    noteTimer = window.setTimeout(() => { $("note").hidden = true; }, 4000);
}
function updateButtons() {
    $("sound").textContent = video.muted ? "Som: desligado" : "Som: ligado";
    $("control").textContent = !(session === null || session === void 0 ? void 0 : session.active) ? "Controle: só assistindo" : pointerMode ? "Ponteiro: ligado" : "Controle: ligar ponteiro";
}
function hideBar() {
    var _a;
    clearTimeout(barTimer);
    $("bar").hidden = true;
    (_a = document.activeElement) === null || _a === void 0 ? void 0 : _a.blur();
}
function armBar() {
    clearTimeout(barTimer);
    barTimer = window.setTimeout(hideBar, 5000);
}
function showBar() {
    $("bar").hidden = false;
    updateButtons();
    focusFirst();
    armBar();
}
function setSound(on) {
    video.muted = !on;
    updateButtons();
    if (on)
        void video.play().catch(() => { video.muted = true; updateButtons(); note("Esta TV não permitiu ligar o som"); });
}
function pauseVideo() {
    if (!session || paused)
        return;
    neutralizeGamepads();
    paused = true;
    pointerMode = false;
    video.pause();
    video.muted = true;
    updateButtons();
    if (view === "video") {
        hideBar();
        $("paused").hidden = false;
        focusFirst();
    }
}
async function resumeVideo() {
    if (!session || !paused || document.hidden)
        return;
    paused = false;
    $("paused").hidden = true;
    try {
        await video.play();
    }
    catch (_a) {
        paused = false;
        pauseVideo();
        return;
    }
    syncGamepads();
}
video.onloadeddata = () => { if (session && paused && view === "wait") {
    show("video");
    $("paused").hidden = false;
    focusFirst();
} };
document.addEventListener("visibilitychange", () => { if (document.hidden)
    pauseVideo(); });
function point(dx, dy) {
    const s = controller();
    if (!s)
        return;
    const next = [cursor[0] + dx, cursor[1] + dy].map(n => Math.max(0, Math.min(n, 1)));
    if (send(s, { kind: "point", generation: s.generation, x: next[0], y: next[1] }))
        cursor = next;
}
function askExit() {
    hideBar();
    $("confirm").hidden = false;
    focusFirst();
}
function closeDiag() {
    if ($("diag").hidden)
        return;
    $("diag").hidden = true;
    focusFirst();
}
function leaveSession() {
    end();
    void pair("Sessão encerrada.");
}
const gamepadMap = [
    [0, 0x1000], [1, 0x2000], [2, 0x4000], [3, 0x8000],
    [4, 0x0100], [5, 0x0200], [8, 0x0020], [9, 0x0010],
    [10, 0x0040], [11, 0x0080], [12, 0x0001], [13, 0x0002],
    [14, 0x0004], [15, 0x0008], [16, 0x0400],
];
const sentPads = new Map();
const rumbled = new Set();
let padLoop;
function pads() {
    var _a;
    try {
        return Array.from(((_a = navigator.getGamepads) === null || _a === void 0 ? void 0 : _a.call(navigator)) || []);
    }
    catch (_b) {
        return [];
    }
}
function quiet(result) {
    if (result && typeof result.catch === "function")
        result.catch(() => { });
}
function stopRumble(slot) {
    var _a, _b, _c;
    try {
        quiet((_c = (_b = (_a = pads()[slot]) === null || _a === void 0 ? void 0 : _a.vibrationActuator) === null || _b === void 0 ? void 0 : _b.reset) === null || _c === void 0 ? void 0 : _c.call(_b));
    }
    catch ( /* unsupported */_d) { /* unsupported */ }
}
function rumble(slot, large, small) {
    var _a;
    if (large === 0 && small === 0) {
        rumbled.delete(slot);
        stopRumble(slot);
        return;
    }
    try {
        const actuator = (_a = pads()[slot]) === null || _a === void 0 ? void 0 : _a.vibrationActuator;
        if (!(actuator === null || actuator === void 0 ? void 0 : actuator.playEffect))
            return;
        rumbled.add(slot);
        quiet(actuator.playEffect("dual-rumble", { duration: 500, strongMagnitude: large / 255, weakMagnitude: small / 255 }));
    }
    catch ( /* unsupported */_b) { /* unsupported */ }
}
function neutralPad(slot) {
    if (session)
        send(session, { kind: "gamepad", generation: session.generation, slot, attached: 0, buttons: 0, lt: 0, rt: 0, lx: 0, ly: 0, rx: 0, ry: 0 });
    stopRumble(slot);
}
function neutralizeGamepads() {
    if (padLoop !== undefined) {
        cancelAnimationFrame(padLoop);
        padLoop = undefined;
    }
    const slots = Array.from(sentPads.keys());
    rumbled.forEach(slot => { if (slots.indexOf(slot) < 0)
        slots.push(slot); });
    slots.forEach(neutralPad);
    sentPads.clear();
    rumbled.clear();
}
const clamp = (v, lo, hi) => typeof v === "number" && Number.isFinite(v) ? Math.max(lo, Math.min(hi, v)) : 0;
function axis(v, invert) {
    const n = clamp(v, -1, 1), s = invert ? -n : n;
    return s === 0 ? 0 : Math.max(-32768, Math.min(32767, Math.round(s < 0 ? s * 32768 : s * 32767)));
}
function readPad(pad) {
    var _a, _b, _c, _d, _e, _f, _g, _h, _j;
    let buttons = 0;
    for (const [index, mask] of gamepadMap) {
        const b = (_a = pad.buttons) === null || _a === void 0 ? void 0 : _a[index];
        if (b && (b.pressed || b.value > 0.5))
            buttons |= mask;
    }
    return {
        buttons,
        lt: Math.round(clamp((_c = (_b = pad.buttons) === null || _b === void 0 ? void 0 : _b[6]) === null || _c === void 0 ? void 0 : _c.value, 0, 1) * 255),
        rt: Math.round(clamp((_e = (_d = pad.buttons) === null || _d === void 0 ? void 0 : _d[7]) === null || _e === void 0 ? void 0 : _e.value, 0, 1) * 255),
        lx: axis((_f = pad.axes) === null || _f === void 0 ? void 0 : _f[0], false), ly: axis((_g = pad.axes) === null || _g === void 0 ? void 0 : _g[1], true),
        rx: axis((_h = pad.axes) === null || _h === void 0 ? void 0 : _h[2], false), ry: axis((_j = pad.axes) === null || _j === void 0 ? void 0 : _j[3], true),
    };
}
function pollPads() {
    padLoop = undefined;
    const s = controller();
    if (!s)
        return;
    const list = pads();
    for (let slot = 0; slot < 4; slot++) {
        const pad = list[slot];
        if (pad && pad.connected) {
            const state = readPad(pad);
            const key = [state.buttons, state.lt, state.rt, state.lx, state.ly, state.rx, state.ry].join(":");
            if (sentPads.get(slot) !== key && send(s, Object.assign({ kind: "gamepad", generation: s.generation, slot, attached: 1 }, state)))
                sentPads.set(slot, key);
        }
        else if (sentPads.has(slot)) {
            neutralPad(slot);
            sentPads.delete(slot);
            rumbled.delete(slot);
        }
    }
    padLoop = requestAnimationFrame(pollPads);
}
function syncGamepads() {
    if (padLoop === undefined && controller())
        padLoop = requestAnimationFrame(pollPads);
}
window.addEventListener("gamepadconnected", syncGamepads);
window.addEventListener("gamepaddisconnected", e => {
    var _a;
    const slot = (_a = e.gamepad) === null || _a === void 0 ? void 0 : _a.index;
    if (sentPads.has(slot) || rumbled.has(slot)) {
        neutralPad(slot);
        sentPads.delete(slot);
        rumbled.delete(slot);
    }
});
window.addEventListener("blur", neutralizeGamepads);
window.addEventListener("focus", syncGamepads);
// Remote control. Tizen only delivers colour and media keys after they are registered.
for (const name of ["ColorF0Red", "ColorF1Green", "ColorF2Yellow", "ColorF3Blue", "MediaPlayPause", "MediaPlay", "MediaPause"]) {
    try {
        (_c = (_b = (_a = tv.tizen) === null || _a === void 0 ? void 0 : _a.tvinputdevice) === null || _b === void 0 ? void 0 : _b.registerKey) === null || _c === void 0 ? void 0 : _c.call(_b, name);
    }
    catch ( /* key not on this remote */_k) { /* key not on this remote */ }
}
const backKeys = [10009, 461, 27, 8];
const supported = !!window.RTCPeerConnection;
let lastKey = 0;
function back() {
    if (!$("confirm").hidden) {
        $("confirm").hidden = true;
        focusFirst();
        return;
    }
    if (!$("diag").hidden) {
        closeDiag();
        return;
    }
    if (view === "video") {
        if (!$("bar").hidden)
            hideBar();
        else if (pointerMode) {
            pointerMode = false;
            updateButtons();
            note("Ponteiro desligado");
        }
        else
            askExit();
    }
    else if (view === "wait")
        leaveSession();
    else if (view === "error" && supported)
        void pair();
    else if (history.length > 1)
        history.back();
}
function toggleDiag() {
    if ($("diag").hidden)
        openDiag();
    else
        closeDiag();
}
document.addEventListener("keydown", e => {
    var _a;
    const code = e.keyCode;
    lastKey = code;
    if (backKeys.indexOf(code) >= 0) {
        e.preventDefault();
        if (!e.repeat)
            back();
        return;
    }
    if (code === 403) {
        e.preventDefault();
        if (view === "video")
            askExit();
        else
            back();
        return;
    }
    if (code === 404) {
        e.preventDefault();
        if (view === "video" && !paused) {
            setSound(video.muted);
            note(video.muted ? "Som desligado" : "Som ligado");
        }
        return;
    }
    if (code === 405) {
        e.preventDefault();
        toggleDiag();
        return;
    }
    if (code === 415 || code === 19 || code === 10252 || code === 179) {
        e.preventDefault();
        if (view !== "video" || e.repeat)
            return;
        if (paused) {
            if (code !== 19)
                void resumeVideo();
        }
        else if (code === 415)
            setSound(true);
        else
            pauseVideo();
        return;
    }
    const dir = code === 37 ? "left" : code === 38 ? "up" : code === 39 ? "right" : code === 40 ? "down" : undefined;
    const ok = code === 13;
    if (!dir && !ok)
        return;
    e.preventDefault();
    // The first OK of a session is the user gesture that lets the sound start.
    if (ok && view === "video" && !soundTried && !paused) {
        soundTried = true;
        setSound(true);
    }
    if (view === "video" && topLayer() === $("video")) {
        if (pointerMode && $("bar").hidden) {
            if (dir)
                point(dir === "left" ? -.03 : dir === "right" ? .03 : 0, dir === "up" ? -.03 : dir === "down" ? .03 : 0);
            else
                point(0, 0);
            return;
        }
        if ($("bar").hidden) {
            showBar();
            return;
        }
        armBar();
    }
    if (dir)
        move(dir);
    else if (!e.repeat)
        (_a = document.activeElement) === null || _a === void 0 ? void 0 : _a.click();
});
const actions = {
    theme: () => {
        theme = (theme + 1) % themes.length;
        applyTheme();
        try {
            localStorage.setItem("stream-theme", themes[theme]);
        }
        catch ( /* storage disabled */_a) { /* storage disabled */ }
    },
    "pair-diag": openDiag, "error-diag": openDiag, "bar-diag": openDiag,
    "diag-close": closeDiag,
    "wait-cancel": leaveSession,
    retry: () => void pair(),
    sound: () => setSound(video.muted),
    control: () => {
        if (!(session === null || session === void 0 ? void 0 : session.active)) {
            note("Peça o controle a quem está no computador");
            return;
        }
        pointerMode = !pointerMode;
        updateButtons();
        if (pointerMode) {
            hideBar();
            note("Setas movem o ponteiro. Voltar desliga.");
            point(0, 0);
        }
    },
    exit: askExit, "paused-exit": askExit,
    resume: () => void resumeVideo(),
    "confirm-no": () => { $("confirm").hidden = true; focusFirst(); },
    "confirm-yes": leaveSession,
};
for (const id of Object.keys(actions))
    $(id).onclick = actions[id];
let stats = {}, lastSample;
let platformVersion = "", model = "";
async function sample() {
    const s = session;
    if (!(s === null || s === void 0 ? void 0 : s.pc) || s.closed) {
        lastSample = undefined;
        return;
    }
    const report = await s.pc.getStats();
    if (s.closed)
        return;
    const next = {};
    report.forEach((item) => {
        if (item.type === "candidate-pair" && item.state === "succeeded" && item.nominated !== false && item.currentRoundTripTime != null)
            next.rttMs = Math.round(item.currentRoundTripTime * 1000);
        const isVideo = (item.kind || item.mediaType) === "video";
        // Older engines keep size and jitter buffer on the "track" entry.
        if ((item.type === "track" || item.type === "inbound-rtp") && isVideo) {
            if (item.frameWidth && item.frameHeight)
                next.resolution = item.frameWidth + "x" + item.frameHeight;
            if (item.jitterBufferDelay != null && item.jitterBufferEmittedCount)
                next.jitterBufferMs = Math.round(item.jitterBufferDelay / item.jitterBufferEmittedCount * 1000);
        }
        if (item.type === "inbound-rtp" && isVideo) {
            const codec = item.codecId ? report.get(item.codecId) : undefined;
            if (codec === null || codec === void 0 ? void 0 : codec.mimeType)
                next.codec = codec.mimeType.split("/")[1];
            next.framesDecoded = item.framesDecoded || 0;
            next.framesDropped = item.framesDropped || 0;
        }
    });
    if (!next.resolution && video.videoWidth)
        next.resolution = video.videoWidth + "x" + video.videoHeight;
    const now = Date.now(), frames = next.framesDecoded || 0;
    if (lastSample && now > lastSample.at)
        next.fps = Math.round(Math.max(0, frames - lastSample.frames) * 1000 / (now - lastSample.at));
    lastSample = { at: now, frames };
    stats = next;
}
function platform() {
    const ua = navigator.userAgent;
    if (tv.tizen || /Tizen/i.test(ua))
        return "Tizen";
    if (tv.webOS || /Web0S|webOS/i.test(ua))
        return "webOS";
    return "outra";
}
function codecs() {
    var _a, _b, _c;
    const list = (_c = (_b = (_a = window.RTCRtpReceiver) === null || _a === void 0 ? void 0 : _a.getCapabilities) === null || _b === void 0 ? void 0 : _b.call(_a, "video")) === null || _c === void 0 ? void 0 : _c.codecs;
    if (!list)
        return null;
    const has = (name) => list.some(c => c.mimeType.toLowerCase() === "video/" + name);
    const profiles = [];
    for (const c of list) {
        if (c.mimeType.toLowerCase() !== "video/h264")
            continue;
        const id = /profile-level-id=([0-9a-fA-F]{6})/.exec(c.sdpFmtpLine || "");
        if (id && profiles.indexOf(id[1]) < 0)
            profiles.push(id[1]);
    }
    return { h264: has("h264"), h264Profiles: profiles, h265: has("h265"), vp8: has("vp8"), vp9: has("vp9"), av1: has("av1") || has("av1x") };
}
function mse() {
    const source = window.MediaSource;
    if (!(source === null || source === void 0 ? void 0 : source.isTypeSupported))
        return null;
    const can = (codec) => source.isTypeSupported('video/mp4; codecs="' + codec + '"');
    return { h264_4k60: can("avc1.640034"), hevcMain: can("hvc1.1.6.L153.B0"), hevcMain10: can("hvc1.2.4.L153.B0"), av1: can("av01.0.13M.08") };
}
function report() {
    const chromium = /Chrom(?:e|ium)\/([\d.]+)/.exec(navigator.userAgent);
    return {
        app: "stream-tv",
        userAgent: navigator.userAgent,
        chromium: chromium ? chromium[1] : null,
        platform: platform(),
        platformVersion,
        model,
        screen: screen.width + "x" + screen.height,
        devicePixelRatio,
        videoCodecs: codecs(),
        mse: mse(),
        gamepads: pads().filter((p) => !!p).map(p => ({
            index: p.index, id: p.id, mapping: p.mapping, buttons: p.buttons.length, axes: p.axes.length,
            vibration: !!p.vibrationActuator,
        })),
        lastKey,
        session: session ? Object.assign({ state: session.pc ? session.pc.connectionState || session.pc.iceConnectionState : "joining", control: session.active }, stats) : null,
    };
}
tv.streamTvReport = report;
function renderDiag() {
    const r = report();
    const yes = (v) => v ? "sim" : "não";
    const c = r.videoCodecs, m = r.mse, s = r.session;
    const rows = [
        ["Motor", r.chromium ? "Chromium " + r.chromium : "não identificado"],
        ["Plataforma", [r.platform, r.platformVersion, r.model].filter(Boolean).join(" ")],
        ["Navegador", r.userAgent],
        ["Tela", r.screen + " · densidade " + r.devicePixelRatio],
        ["WebRTC H.264", c ? yes(c.h264) + (c.h264Profiles.length ? " (" + c.h264Profiles.join(", ") + ")" : "") : "não informado"],
        ["WebRTC outros", c ? "HEVC " + yes(c.h265) + " · VP8 " + yes(c.vp8) + " · VP9 " + yes(c.vp9) + " · AV1 " + yes(c.av1) : "não informado"],
        ["Decodificação (MSE)", m ? "H.264 4K60 " + yes(m.h264_4k60) + " · HEVC " + yes(m.hevcMain) + " · HEVC 10 bits " + yes(m.hevcMain10) + " · AV1 " + yes(m.av1) : "não informado"],
        ["Controles", r.gamepads.length ? r.gamepads.map(p => p.id).join("; ") : "nenhum"],
        ["Última tecla", r.lastKey],
    ];
    if (s)
        rows.push(["Vídeo", [s.codec, s.resolution, s.fps !== undefined ? s.fps + " fps" : ""].filter(Boolean).join(" · ") || "aguardando"], ["Quadros descartados", s.framesDropped !== undefined ? s.framesDropped : "—"], ["Rede", (s.rttMs !== undefined ? s.rttMs + " ms de ida e volta" : "—") + (s.jitterBufferMs !== undefined ? " · fila de " + s.jitterBufferMs + " ms" : "")]);
    const list = $("diag-list");
    while (list.firstChild)
        list.removeChild(list.firstChild);
    for (const [name, value] of rows) {
        const dt = document.createElement("dt"), dd = document.createElement("dd");
        dt.textContent = name;
        dd.textContent = String(value);
        list.appendChild(dt);
        list.appendChild(dd);
    }
    $("diag-json").textContent = JSON.stringify(r);
}
function openDiag() {
    if (view === "video")
        hideBar();
    $("diag").hidden = false;
    renderDiag();
    focusFirst();
}
setInterval(() => {
    void sample().catch(() => { }).then(() => { if (!$("diag").hidden)
        renderDiag(); });
}, 1000);
try {
    const version = (_f = (_e = (_d = tv.tizen) === null || _d === void 0 ? void 0 : _d.systeminfo) === null || _e === void 0 ? void 0 : _e.getCapability) === null || _f === void 0 ? void 0 : _f.call(_e, "http://tizen.org/feature/platform.version");
    if (typeof version === "string")
        platformVersion = version;
}
catch ( /* not granted */_l) { /* not granted */ }
try {
    (_h = (_g = tv.webOS) === null || _g === void 0 ? void 0 : _g.deviceInfo) === null || _h === void 0 ? void 0 : _h.call(_g, info => { platformVersion = info.version || ""; model = info.modelName || ""; });
}
catch ( /* webOSTV.js absent */_m) { /* webOSTV.js absent */ }
if (!supported) {
    show("error");
    $("error-text").textContent = "O navegador desta TV não tem WebRTC.";
    $("retry").hidden = true;
    focusFirst();
}
else
    void pair();
export {};
