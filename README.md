# FunPay Tray

Неофіційний клієнт [FunPay](https://funpay.com) для Windows, повністю на Rust. Живе в треї, показує сповіщення про нові
повідомлення і тримає вас онлайн. Без браузера й WebView всередині.

*(English below.)*

## Що вміє

- **Повідомлення**: чати, історія, надсилання тексту й зображень, що зараз дивиться покупець.
- **Сповіщення Windows зі звуком**, коли ви не в застосунку. Відповісти можна просто зі сповіщення.
- **Продажі, Покупки, Фінанси**: таблиці як на сайті, суми за день, тиждень і місяць, експорт у CSV.
- **Увесь FunPay у вікні**: каталог ігор, пропозиції та покупка, профілі продавців, налаштування акаунту, сповіщення,
  загальний чат, правила. Сторінки сайту малюються нативно, без браузера всередині.
- **Замовлення з усіма подробицями**: опис, видані ключі, чат, повернення коштів, підтвердження, відгук і відповідь на нього.
- **Мої пропозиції**: вмикання й вимикання, швидка зміна ціни та наявності, зміна багатьох цін на відсоток, додавання,
  редагування, видалення.
- **Виведення коштів** з попереднім переглядом і кодом автентифікатора.
- **Відгуки**: хто, що й скільки зірок поставив, ваші відповіді, рейтинг і фільтр за зірками. Новий відгук позначено біля
  вкладки, а зі сповіщення про нього в чаті він відкривається одним кліком.
- **Онлайн, поки ПК увімкнено**: запуск разом із Windows, прихований у треї, перепідключення після сну.
- **Автопідняття пропозицій**, щойно FunPay дозволяє.
- **Теми**: дев'ять готових, власні кольори, фон чату, бульбашки або список. Тему можна скопіювати кодом і надіслати другу.
- **Шаблони відповідей** з `{name}` і `{me}`.
- **Автоматичні повідомлення**: привітання для того, хто пише вперше, подяка після оплати й після підтвердження. Хто вже
  залишав відгук, прохання про нього не отримає. Вимкнені, доки ви їх не ввімкнете.
- **Нотатки про покупців і закріплені чати**, лише на вашому ПК. Замовлення покупця відкриваються одним кліком із чату.
- **Фото з чату** відкриваються в застосунку: масштаб коліщатком, стрілки між фото. Скриншот вставляється через Ctrl+V.
- **Нагадування** про непрочитане, тихі години, окремий звук для замовлень, Ctrl+Alt+F відкриває вікно звідусіль.
- **Автооновлення** з Releases цього репозиторію.
- **Колір покупця** показує, скільки замовлень він у вас зробив: 1, 2–4, 5–9, 10+.
- Українська та англійська мови.

## Встановлення

1. Завантажте `funpay-tray.exe` з [Releases](../../releases) і запустіть. Він сам встановиться для вашого користувача, без
   прав адміністратора: ярлики в меню «Пуск» і на робочому столі, запуск разом із Windows.
2. Увійдіть на funpay.com у браузері, натисніть F12, відкрийте Application → Cookies → funpay.com.
3. Скопіюйте значення `golden_key` і натисніть «Вставити» в застосунку.

Далі застосунок оновлюється сам, поки його вікно закрите; вимкнути можна в налаштуваннях. Щоб видалити: Налаштування Windows → Програми → FunPay Tray. Автозапуск
вимикається в налаштуваннях застосунку. Програма лежить у `%LOCALAPPDATA%\Programs\FunPay Tray`, дані в
`%APPDATA%\FunPayTray`.

Файл не підписаний, тому Windows SmartScreen може показати попередження: «Докладніше» → «Виконати в будь-якому разі».

> `golden_key` відкриває ваш акаунт, як пароль. Нікому його не надсилайте. Застосунок шифрує його через Windows DPAPI
> для вашого користувача, надсилає лише на funpay.com і не передає навіть власному вікну.

## Пам'ять

У треї працює лише маленька служба. Вікно є окремим процесом, який завершується, коли ви його закриваєте, і повертає всю
свою пам'ять системі.

## Варто знати

- Поки застосунок працює, він опитує FunPay, і тому ви онлайн. Коли ПК вимкнено або спить, ви офлайн.
- Відкритий чат позначається прочитаним, лише коли вікно справді перед вами.
- Застосунок не робить нічого з грошима: виведення відкривається на сайті.
- Мережа: funpay.com, sfunpay.com (зображення) і GitHub (оновлення). Ключ іде лише на funpay.com. Оновлення приймається
  тільки з цього репозиторію, через HTTPS і з правильною контрольною сумою SHA-256.
- Це не продукт FunPay. Якщо сайт змінить формат даних, щось може перестати працювати до оновлення.

---

## English

An unofficial, fully native FunPay client for Windows, written in Rust. It lives in the tray, notifies you about new
messages with a sound, and keeps you online. There is no browser or WebView inside.

Run `funpay-tray.exe` from [Releases](../../releases). It installs itself for the current user, without admin rights: Start
menu and desktop shortcuts, and it starts with Windows. It then updates itself from this repository's releases while its window
is closed (HTTPS, SHA-256 checked, can be turned off). Remove it in Windows Settings → Apps.
Then paste the `golden_key` cookie from a browser where you are signed in. The key works like a password: it is stored encrypted with Windows DPAPI and sent only to funpay.com. Switch the
interface to English in Settings (Налаштування → Мова).

### How it works

One executable, two processes:

| Process | Job | Lifetime |
| --- | --- | --- |
| tray service | session, polling, notifications, sound, raising offers | always |
| window (`--ui`) | interface (egui on OpenGL), images | while the window is open |

They talk over a pipe with one JSON message per line. The window never receives the key.

`src/api.rs` holds the requests, `src/parse.rs` reads the answers, `src/core.rs` the service, `src/platform/windows.rs` everything Win32 and
WinRT, `src/ui/` the window.

### Build

```
cargo build --release
```

Needs Rust 1.95 or newer. To try it without an account, run the pretend server and sign in with `testkey1234`:

```
python tools/mock_funpay.py 8099
set FUNPAY_TRAY_BASE=http://127.0.0.1:8099
cargo run
```

### Credits

Font: [Inter](https://rsms.me/inter/), SIL Open Font License (`assets/Inter-OFL.txt`). Emoji: Noto Emoji (SIL Open Font
License) and emoji-icon-font (MIT), as shipped with egui. Code: MIT.
