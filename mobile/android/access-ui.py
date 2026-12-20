"""Check approval, password, and invitation transitions on a disposable AVD."""
import re
import time
from emulator_ui import shell, package, find, tap, ui, check_focus

invite = "Já tenho um convite"
guest = "Entrar com senha"


def fields(items):
    return [n for n in items if n["class"].endswith("EditText")]


def enabled(items):
    return find(items, "Conectar")["enabled"] == "true"


def approval(items, ready):
    assert enabled(items) == ready and len(fields(items)) == 1
    assert find(items, guest)["checked"] == "false"
    assert find(items, invite)["checked"] == "false"


def empty_secret(items, hint):
    assert not enabled(items) and len(fields(items)) == 2
    secret = fields(items)[1]
    assert secret["password"] == "true" and secret["text"] in ("", hint)
    return secret


def enter(field, text):
    tap(field)
    shell("input", "text", text)
    if "mInputShown=true" in shell("dumpsys", "input_method"):
        shell("input", "keyevent", "KEYCODE_BACK")
    return ui()


def bounds(item):
    return tuple(map(int, re.findall(r"\d+", item["bounds"])))


def scroll(items, down):
    panes = [bounds(n) for n in items if n["scrollable"] == "true"]
    if not panes:
        return items
    left, top, right, bottom = max(panes, key=lambda b: b[3]-b[1])
    x = (left+right)//2
    a, b = top+(bottom-top)//5, bottom-(bottom-top)//5
    if down:
        a, b = b, a
    shell("input","swipe",str(x),str(a),str(x),str(b),"320")
    return ui()


def option(items, title):
    label = find(items,title)
    x1,y1,x2,y2 = bounds(label)
    for node in items:
        left,top,right,bottom = bounds(node)
        if (node["checkable"] == "true" and left <= (x1+x2)//2 <= right
                and top <= (y1+y2)//2 <= bottom):
            return node
    raise AssertionError("No accessible switch for "+title)


def measurement(items):
    return next(n for n in items if n["text"].startswith("Medir próxima sessão"))


def background_return():
    pid = shell("pidof",package).strip()
    shell("input","keyevent","KEYCODE_HOME")
    deadline = time.monotonic()+12
    while package in check_focus():
        if time.monotonic()>deadline:
            raise TimeoutError("Home did not take focus")
        time.sleep(.25)
    time.sleep(1)
    shell("am","start","-W","--activity-single-top","-n",package+"/local.stream.MainActivity")
    items = ui()
    assert shell("pidof",package).strip() == pid
    find(items, "Adicionar por IP")
    assert not fields(items) and not any(n["text"] in ("Conectar","Sair") for n in items)
    return items


shell("am","force-stop",package)
shell("am","start","-W","-n",package+"/local.stream.MainActivity")
tap(find(ui(), "Adicionar por IP"))
items = ui()
approval(items, False)
items = enter(fields(items)[0], "192.0.2.1")
approval(items, True)
tap(find(items, invite))
items = enter(empty_secret(ui(), "Convite de sessão"), "example.token")
assert enabled(items)
tap(find(items, invite))
items = ui()
approval(items, True)
tap(find(items, invite))
items = enter(empty_secret(ui(), "Convite de sessão"), "example.token")
assert enabled(items)
tap(find(items, guest))
items = ui()
assert not any(n["text"] == invite for n in items)
items = enter(empty_secret(items, "Senha de visualização"), "short")
assert not enabled(items)
items = enter(fields(items)[1], "testonly")
assert enabled(items)
tap(find(items, guest))
items = ui()
approval(items, True)
tap(find(items, guest))
items = enter(empty_secret(ui(), "Senha de visualização"), "testonlypass")
assert enabled(items)
tap(find(items, "Cancelar"))
tap(find(ui(), "Adicionar por IP"))
items = ui()
approval(items, False)
tap(find(items, invite))
items = ui()
empty_secret(items, "Convite de sessão")
tap(find(items, "Cancelar"))
print("OK approval by IP, optional invitation, guest password, clearing after collapse, mode changes and cancel")


# No OS prompts and no persistent settings. Use two session-only toggles.
items = ui()
assert measurement(items)["checked"] == "false"
tap(measurement(items))
temporary = ("Biblioteca de aplicativos", "Trocar texto")
disable = "Desligar todos os acessos"
summary = "Na próxima conexão — biblioteca, troca de texto"
for clear in (True,False):
    items = scroll(ui(),True)
    for title in temporary:
        switch = option(items,title)
        assert switch["checked"] == "false"
        tap(switch)
        items = ui()
        assert option(items,title)["checked"] == "true"
    items = scroll(items,False)
    find(items,summary)
    assert measurement(items)["checked"] == "true"
    if clear:
        tap(find(items,disable))
        items = ui()
        assert all(n["text"] not in (disable,summary) for n in items)
        assert measurement(items)["checked"] == "true"
        print("OK optional access summary and reset without changing diagnostic choice")
# The synthetic destination is never confirmed. A cancelled review must
# preserve the choices, while leaving the app must revoke them.
confirm = "Confirmar e conectar"
for background in (False,True):
    tap(find(items,"Adicionar por IP"))
    items = enter(fields(ui())[0],"192.0.2.1")
    if background:
        tap(find(items,invite))
        items = enter(empty_secret(ui(),"Convite de sessão"),"example.token")
    assert enabled(items)
    tap(find(items,"Conectar"))
    items = ui()
    find(items,"Usar estes recursos nesta sessão?")
    find(items,confirm)
    assert any(n["text"].split() == ["192.0.2.1","biblioteca,","troca","de","texto"] for n in items)
    assert not fields(items) and all("example.token" not in n["text"] for n in items)
    if background:
        items = background_return()
        assert all(n["text"].casefold() not in (summary.casefold(),disable.casefold(),confirm.casefold()) for n in items)
        assert measurement(items)["checked"] == "false"
        tap(measurement(items))
        items = ui()
    else:
        tap(find(items,"Cancelar"))
        items = ui()
        find(items,summary)
        assert measurement(items)["checked"] == "true"
        assert not fields(items) and all(n["text"] != "Sair" for n in items)
print("OK explicit destination and resources, cancel keeps choices, background discards review")

for method, hint, sample in ((guest,"Senha de visualização","testonlypass"),
                             (invite,"Convite de sessão","example.token")):
    tap(find(items,"Adicionar por IP"))
    items = enter(fields(ui())[0], "192.0.2.1")
    tap(find(items,method))
    items = enter(empty_secret(ui(),hint),sample)
    assert enabled(items)
    items = background_return()
    assert measurement(items)["checked"] == "false"
    tap(find(items,"Adicionar por IP"))
    items = ui()
    approval(items,False)
    tap(find(items,method))
    items = ui()
    empty_secret(items,hint)
    tap(find(items,"Cancelar"))
    items = ui()
items = scroll(items,True)
assert all(option(items,title)["checked"] == "false" for title in temporary)
print("OK background clears password, invitation, address, library, text and measurement")
