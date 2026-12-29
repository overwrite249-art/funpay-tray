"""Pretend FunPay pages for the app's offers part, used by mock_funpay.py."""
import json
import re
import urllib.parse as up
from html import escape

NAMES = {("lots", 210): "Послуги World of Warcraft", ("lots", 211): "Предмети World of Warcraft", ("chips", 2): "Золото World of Warcraft", ("lots", 1086): "Ключі Steam"}


def new(i, title, server, price, amount="", **more):
    return {"id": i, "title": title, "server": server, "price": price, "amount": amount, "on": True, "deleted": False, "desc": f"Опис <{i}>\nдругий рядок & далі", "auto": False, "listed": None} | more


GOODS = ["Прокачка персонажа 60-70 & екіпірування", "Проходження підземелля +10, швидко і без передачі акаунта, з гарантією повернення коштів", "Арена 1800, будь-який клас", "Фарм репутації"]
OFFERS = {
    ("lots", 210): [new(5000 + i, f"{GOODS[i % 4]} #{i + 1}", ["Kazzak", "Drak'thul", "Silvermoon"][i % 3], round(20 + i * 17.35, 2), "" if i % 9 == 4 else 1 + i * 37 % 1500) for i in range(57)],
    ("lots", 211): [],
    ("lots", 1086): [new(6000, "Hollow Knight, region free", "", 89.5, auto=True), new(6001, "Stardew Valley, UA", "", 0.01), new(6002, "Terraria", "", 1250)],
}
some = {o["id"]: o for list_ in OFFERS.values() for o in list_}
some[5002]["on"] = False       # switched off
some[5003]["listed"] = 77.7    # the list shows another price than the editor
some[5005]["odd"] = True       # its editor has no price
some[5006]["deaf"] = True      # FunPay refuses to save it


def rows(key, own):
    out = []
    for o in OFFERS[key]:
        if o["deleted"] or not (own or o["on"]):
            continue
        href = f'https://funpay.com/uk/lots/offerEdit?node={key[1]}&amp;offer={o["id"]}&amp;location=trade' if own else f'https://funpay.com/uk/lots/offer?id={o["id"]}'
        server = f'<div class="tc-server hidden-xs">{escape(o["server"])}</div>' if o["server"] else ""
        amount = f'<div class="tc-amount hidden-xxs">{o["amount"]}</div>' if key[1] == 210 else ""
        icons = f'<div class="sc-offer-icons">{"<i class=auto-dlv-icon></i>" if o["auto"] else ""}</div>'
        act = f'<i class="fa fa-eye{"-slash" if o["on"] else ""}" data-action="{"deactivate" if o["on"] else "activate"}"></i> <i class="fa fa-trash" data-action="delete"></i>' if own else ""
        price = f'{o["listed"] or o["price"]:,.2f}'.replace(",", " ")
        out.append(f'<a href="{href}" class="tc-item {"" if o["on"] else "warning deactivated"}" data-offer="{o["id"]}">{server}<div class="tc-desc"><div class="tc-visible-inside"><div class="tc-server-inside">{escape(o["server"])}</div></div>'
                   f'<div class="tc-desc-text">{escape(o["title"])}</div></div>{amount}<div class="tc-price" data-s="{o["price"]}"><div>{price} <span class="unit">₴</span></div>{icons}{act}</div></a>')
    return "".join(out)


def table(key, own):
    head = '<div class="tc-header"><div class="tc-server hidden-xs">Сервер</div><div class="tc-desc">Опис</div><div class="tc-price sort">Ціна <i class="fa"></i></div></div>'
    return f'<div class="tc table-hover table-clickable tc-short showcase-table tc-sortable{" showcase-has-actions" if own else ""}" data-section-type="{key[0][:-1]}">{head}{rows(key, own) if key in OFFERS else ""}</div>'


def profile():
    """Sections and offers on the account's own profile. An empty one isn't there."""
    out = []
    for (kind, i), name in NAMES.items():
        # 211 stays for the page that raises offers.
        if i in (2, 211) or any(o["on"] and not o["deleted"] for o in OFFERS[kind, i]):
            out.append(f'<div class="offer"><div class="offer-list-title-container"><div class="offer-list-title"><h3><a href="https://funpay.com/uk/{kind}/{i}/trade">{name}</a></h3></div></div>'
                       f'<div class="offer-tc-container">{table((kind, i), False)}</div></div>')
    return "".join(out)


def page(title, body):
    return f'<!DOCTYPE html><html lang="uk"><head><title>{title} / FunPay</title></head><body><div class="user-link-name">Maksym</div><h1 class="page-header">{title}</h1>{body}</body></html>'


def group(label, field, more=""):
    return f'<div class="form-group {more}"><label class="control-label">{label}</label>{field}</div>'


def editor(node, o):
    e = lambda v: escape(str(v), quote=True)
    hidden = "".join(f'<input type="hidden" name="{k}" value="{e(v)}">' for k, v in [
        ("csrf_token", "page-token"), ("form_created_at", 1766999999), ("offer_id", o["id"] if o else 0), ("node_id", node), ("location", "trade"), ("deleted", "")])
    o = o or new(0, "", "", "", "")
    servers = "".join(f'<option value="{s}" {"selected" if s == o["server"] else ""}>{escape(s)}</option>' for s in ["", "Kazzak", "Drak'thul", "Silvermoon"])
    price = "" if o.get("odd") else group("Ціна за 1 шт.", f'<div class="form-group has-feedback"><input type="text" class="form-control" name="price" value="{e(o["price"])}"><span class="form-control-feedback">₴</span></div>')
    check = lambda name, label, on: f'<div class="checkbox"><label><input type="checkbox" name="{name}" {"checked" if on else ""}> {label}</label></div>'
    return (f'<form class="form-offer-editor" action="https://funpay.com/lots/offerSave" method="post" data-offer="{e(json.dumps({"amount": o["amount"]}))}">{hidden}'
            + group("Сервер", f'<select class="form-control" name="server_id">{servers}</select>')
            + group("Короткий опис", f'<input type="text" class="form-control" name="fields[summary][uk]" value="{e(o["title"])}">')
            + group("Докладний опис", f'<textarea class="form-control" name="fields[desc][uk]" rows="5">{escape(o["desc"])}</textarea>')
            + f'<input type="hidden" name="fields[images]" value="11,12">' + price
            + group("Наявність", f'<input type="text" class="form-control" name="amount" value="{e(o["amount"])}">')
            + check("active", "Активна", o["on"]) + check("deactivate_after_sale", "Деактивувати після продажу", False)
            + '<button type="submit" class="btn btn-primary btn-block js-btn-save">Зберегти</button></form>')


def save(form, state):
    """Refuses what a browser would never send, so mistakes show up in tests."""
    must = ["csrf_token", "form_created_at", "offer_id", "node_id", "location", "deleted", "server_id", "fields[summary][uk]", "fields[desc][uk]", "fields[images]", "price", "amount"]
    missing = [k for k in must if k not in form] + (["deactivate_after_sale"] if "deactivate_after_sale" in form else [])
    key = ("lots", int(form.get("node_id", 0)))
    o = next((o for o in OFFERS.get(key, []) if str(o["id"]) == form.get("offer_id")), None)
    state["posts"].append({"offerSave": form, "odd": missing})
    fail = lambda name, text: {"done": False, "error": True, "errors": [[name, text]]}
    if missing or form["csrf_token"] == "page-token":
        return fail("csrf_token", f"Форма застаріла {missing}")
    if not re.fullmatch(r"\d+(\.\d+)?", form["price"]) or float(form["price"]) < 0.01:
        return fail("price", "Невірна ціна")
    if o and o.get("deaf"):
        return fail("price", "Ціна не може бути нижчою за 100 ₴")
    if not o:
        o = new(7000 + len(state["posts"]), "", "", 0)
        OFFERS[key].append(o)
    elif form["fields[images]"] != "11,12" or form["fields[desc][uk]"].replace("\r\n", "\n") != o["desc"]:
        state["posts"][-1]["changed"] = "description or pictures"
    o |= {"title": form["fields[summary][uk]"], "server": form["server_id"], "desc": form["fields[desc][uk]"], "price": float(form["price"]), "listed": None, "amount": form["amount"], "on": "active" in form}
    return {"done": True, "error": False, "errors": [], "url": f"https://funpay.com/lots/{key[1]}/trade"}


def chips():
    out = []
    for i, (server, side, price, amount) in enumerate([("Kazzak", "Орда", 0.35, 50000), ("Kazzak", "Альянс", "", ""), ("Silvermoon", "Альянс", 0.41, 12000)]):
        name = f"offers[{90 + i}][{i % 2}]"
        out.append(f'<div class="tc-item"><div class="tc-server">{server}</div><div class="tc-side">{side}</div><div class="tc-active"><input type="checkbox" name="{name}[active]" {"checked" if i == 0 else ""}></div>'
                   f'<div class="tc-amount"><input type="text" class="form-control amount" name="{name}[amount]" value="{amount}"></div><div class="tc-price"><input type="text" class="form-control price" name="{name}[price]" value="{price}"><span class="unit">₴</span></div></div>')
    return f'<form action="https://funpay.com/chips/saveOffers" method="post"><input type="hidden" name="game" value="1"><input type="hidden" name="chip" value="2"><input type="hidden" name="csrf_token" value="page-token"><div class="tc">{"".join(out)}</div><button type="submit" class="btn btn-primary">Зберегти</button></form>'


def route(handler, path, q, body, state):
    """Answers with handler.reply(...) and returns True if the path is known here.

    path has no language and no slashes around it; q is the query as a dict; body is bytes.
    state is the shared dict of mock_funpay.py; add what was posted to state["posts"].
    """
    html = lambda text: handler.reply(text, kind="text/html") or True
    form = {k: v[-1] for k, v in up.parse_qs(body.decode("utf-8", "replace"), keep_blank_values=True).items()} if handler.command == "POST" else {}
    trade = re.fullmatch(r"(lots|chips)/(\d+)/trade", path)
    if trade:
        key = (trade[1], int(trade[2]))
        if key == ("chips", 2):
            return html(page(NAMES[key], chips()))
        if key not in OFFERS:
            return False
        add = f'<a href="https://funpay.com/uk/lots/offerEdit?node={key[1]}&amp;location=trade" class="btn btn-default">Додати пропозицію</a>'
        return html(page(NAMES[key], add + table(key, True)))
    if path == "lots/offerEdit":
        o = next((o for list_ in OFFERS.values() for o in list_ if str(o["id"]) == q.get("offer")), None)
        return html(page("Редагування пропозиції" if o else "Нова пропозиція", editor(q["node"], o)))
    if path == "lots/offerSave":
        handler.reply(save(form, state))
        return True
    if path in ("offer/toggle", "offer/delete"):
        state["posts"].append({path: form})
        o = next(o for list_ in OFFERS.values() for o in list_ if str(o["id"]) == form["offer_id"])
        if form["csrf_token"] == "" or form["type"] != "lot":
            handler.reply({"error": True, "msg": "Оновіть сторінку"})
            return True
        if o["id"] == 5010 and path == "offer/toggle" and form["action"] == "activate":
            handler.reply({"error": True, "msg": "Заповніть опис пропозиції"})
            return True
        match form["action"]:
            case "activate" | "deactivate":
                o["on"] = form["action"] == "activate"
            case "delete" | "restore":
                o["deleted"] = form["action"] == "delete"
        handler.reply({})
        return True
    return False
