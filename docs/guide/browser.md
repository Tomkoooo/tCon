# Browser

**What you'll get:** your dev server next to your code, and a real Chrome that Claude can drive.

![Browser view listing detected dev servers next to a built-in browser tab](../screenshots/browser.png)

## Open a page

Press **⇧⌘O** and type a URL, `localhost:3000` or just a port. Dev server URLs your terminals print (`Local: http://localhost:5173`) are listed automatically.

## Two engines

| | Built-in tabs | tCon Chrome |
| --- | --- | --- |
| Where | Editor area | Separate Chrome window |
| Engine | System WebView (WebKit on macOS) | Your installed Chrome |
| Logins | Persist in tCon's own store | Dedicated profile |
| DevTools and extensions | Web Inspector only | Full DevTools and extensions |

Choose the engine in **Settings → Browser**. If tCon Chrome does not start, set the Chrome path there or pick another debugging port.

## Import logins

**Settings → Browser → Import sessions** copies logins from Chrome, Brave, Edge or Chromium. Safari and Firefox are not supported.

## Pin a web app

Pin a page such as Adminer, pgweb or Grafana to the activity bar: browser tab → **More → Pin to Sidebar…**.

The tCon dashboard is not a web page, so it is not pinned here: it has its own **Dashboard** button in the activity bar, which you can move among your pins (see [Tasks and agents](tasks-and-agents.md)).

## Use it with Claude

The Browser view's **Use with Claude** helper shows the `chrome-devtools-mcp` setup for the tCon Chrome profile.
