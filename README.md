## octoport

<img width="684" height="465" alt="Screenshot 2026-12-21 at 3 24 59 pm" src="https://github.com/user-attachments/assets/5cba812e-fe80-4f3b-8066-a3fe3a9a7e8f" />

(octoport showing text on a headless rpi environment connected to a dumb tv)

is a cool repository that allows agents (ollama, claude apis or openrouter apis) to access and code hardware that you plug in to whatever hardware is running the agent.

some uses include plugging in a tv to a rasberry pi 5 with octoport running and sshing into that pi, or plugging in a android device (with dev mode on) and letting your agent access/do stuff on your phone.

most closed source/extremely proprietry hardware doesnt work but most things do work pretty well

tldr the harness for hardware and ai


### install

mac:

```
brew install octoport/tap/octoport
```

linux / raspberry pi:

```
curl -LsSf https://github.com/octoport/octoport/releases/download/v0.1.1-alpha/octoport-installer.sh | sh
```

then run `octoport`
