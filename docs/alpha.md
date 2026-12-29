This is an **alpha**: it works every day on its author's Mac and phone, and
things will still change and break. Keep another way to see your screen time if
you depend on it. Each app works on its own; a
[server](https://github.com/eyouga/clockblock/blob/main/docs/server.md) of your
own is only needed to share rules, budgets and history between devices.

**What it records:** which app or site was in front and when, for a year, with
window titles and page addresses (without what follows `?`). Titles can hold
private things, such as the name of a document or a conversation: you can leave
them out, keep less, or record no detail at all, in Settings. It stays on your
device, and goes to your server if you join one. Never recorded: what you type,
and what is on the page.

### Mac (Apple silicon, macOS 14 or newer)
Unzip `clockblock-…-macos-arm64.zip`, then in Terminal, from the unzipped folder:

```sh
sh install.sh
```

Apple hasn't checked this app (it isn't notarised); running the script is you
trusting it. To remove it:
`"$HOME/Library/Application Support/clockblock/bin/clockblockctl" uninstall`.

### Zen (browser)
Needed to see and block sites. In `about:config` set
`xpinstall.signatures.required` to `false`, then in `about:addons` click the
gear, *Install Add-on From File…* and pick `clockblock-…-firefox.xpi`. The
setting lets Zen install any unsigned extension, so only add ones you trust.
Regular Firefox refuses unsigned extensions.

### Android (8 or newer)
Install `clockblock-…-android.apk`, open Clockblock and follow the card on
*Today* to turn on its accessibility service. On Android 13 and newer, first
choose *Allow restricted settings* in the app's info screen. The service sees
which app is in front, never what is on screen. A second one, *Clockblock:
parts of apps*, is only for rules about a part of an app, such as Shorts.

### Check your download
`shasum -a 256 -c SHA256SUMS --ignore-missing`, in the folder you downloaded to.
