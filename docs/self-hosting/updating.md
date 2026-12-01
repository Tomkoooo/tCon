# Update

**What you'll get:** the newest `tcon-host` and phone app without losing logins, repositories or running agents.

Agents run in tmux, so they survive a host restart. After a container restart the host marks the lost ones `interrupted` and the card has a **Resume** button.

## Option 1: update from inside the box

No image rebuild. Use a tmux window and run one cargo build at a time.

```sh
cd /work/tCon && git pull --ff-only          # or: git switch --detach <tag>
cargo build --release -p tcon-host
npm ci --ignore-scripts && npm run build:pwa
mkdir -p ~/bin ~/share
install -m 0755 target/release/tcon-host ~/bin/tcon-host.new && mv ~/bin/tcon-host.new ~/bin/tcon-host
rm -rf ~/share/tcon-web.new && cp -r dist-pwa ~/share/tcon-web.new && rm -rf ~/share/tcon-web && mv ~/share/tcon-web.new ~/share/tcon-web
pkill -x tcon-host    # the supervisor starts the new one in 3 s
```

Reload the phone app. Delete `~/bin/tcon-host` and `~/share/tcon-web` to go back to the copies in the image.

## Option 2: new image

1. [Build and push](deploy.md#build-the-image) an image with the new `TCON_REF`.
2. Change `DEVBOX_IMAGE` and redeploy the stack.
3. Check the phone app and resume interrupted cards.

Copies in `~/bin` and `~/share/tcon-web` win over the image. Delete them if you want the new image's version.

## Claude CLI

The Claude CLI updates itself in `~/.local`. Nothing to do.

## Roll back

Option 1: `git switch --detach <old tag>` and repeat the commands. Option 2: set the old `DEVBOX_IMAGE`.
