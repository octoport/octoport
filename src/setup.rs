use std::path::PathBuf;

use serde_json::{Value, json};

pub struct Config {
    pub provider: String,
    pub model: String,
    pub key: String,
}

fn path() -> PathBuf {
    let home = std::env::var("HOME").expect("no home folder");
    PathBuf::from(home).join(".octoport").join("config.json")
}

pub fn load() -> Option<Config> {
    let text = std::fs::read_to_string(path()).ok()?;
    let saved: Value = serde_json::from_str(&text).ok()?;

    Some(Config {
        provider: saved["provider"].as_str()?.to_string(),
        model: saved["model"].as_str()?.to_string(),
        key: saved["key"].as_str().unwrap_or("").to_string(),
    })
}

fn save(config: &Config) {
    let file = path();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();

    let saved = json!({
        "provider": config.provider,
        "model": config.model,
        "key": config.key,
    });
    std::fs::write(&file, serde_json::to_string_pretty(&saved).unwrap()).unwrap();

    // private
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

const LOGO: &str = "
⠀⠀⠀⠀⢀⣠⣴⡶⠿⠿⠿⠷⣶⣤⡀
⠀⠀⣠⣶⠟⠋⠁⠀⠀⠀⠀⠀⠀⠉⠻⢷⣄
⢀⣾⠟⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⣀⠀⠙⣷⡄
⣼⡏⠀⠀⠀⠶⠆⠀⠀⠀⠀⠀⠀⠘⠛⠀⠀⠈⣿⡀
⢿⡇⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢠⣿⠁
⠈⢿⣦⣤⣀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⣤⣴⡿⠃
⠀⢀⣨⣿⠿⠃⢠⣤⠀⠀⠀⠀⠀⠀⢿⣯⣤⣀⡀
⠀⣾⠏⠀⠀⢠⣿⡏⠀⠀⠀⣿⣧⠀⠀⠀⠉⠙⢻⣧
⠀⢿⣦⣤⣴⠟⢻⣇⠀⠀⣸⡟⠻⣷⣤⣤⣤⣴⡾⠋
⠀⠀⠀⠀⠀⠀⠈⠻⣶⡾⠛⠀⠀⠀⠉⠉⠉⠁
";

pub async fn run() -> Config {
    println!("{}", LOGO);
    cliclack::intro("octoport setup").unwrap();

    let provider = cliclack::select("pick a brain")
        .item("anthropic", "anthropic", "best results, needs a key")
        .item("openrouter", "openrouter", "lots of models, needs a key")
        .item("ollama", "ollama", "free and local, no key")
        .interact()
        .unwrap_or_else(|_| cancel());

    let config = match provider {
        "anthropic" => anthropic().await,
        "openrouter" => openrouter().await,
        _ => ollama().await,
    };

    save(&config);
    cliclack::outro("all set. saved to ~/.octoport, run `octoport setup` to change it").unwrap();
    config
}

async fn anthropic() -> Config {
    let client = reqwest::Client::new();
    let mut model = claude_model();
    let mut key = String::new();

    loop {
        if key.is_empty() {
            let typed: String = cliclack::password("anthropic api key")
                .mask('•')
                .interact()
                .unwrap_or_else(|_| cancel());
            key = typed.trim().to_string();
        }

        let spinner = cliclack::spinner();
        spinner.start("checking key...");

        let body = json!({
            "model": model,
            "max_tokens": 5,
            "messages": [{ "role": "user", "content": "hi" }],
        });
        let res = client
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", &key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await;

        match res {
            Ok(res) if res.status().is_success() => {
                spinner.stop("key works");
                return Config {
                    provider: "anthropic".to_string(),
                    model,
                    key,
                };
            }
            Ok(res) if res.status() == 404 => {
                spinner.error(format!("can't find a model called {}, pick again", model));
                model = claude_model();
            }
            Ok(res) => {
                spinner.error(format!("that key didn't work ({}), try again", res.status()));
                key.clear();
            }
            Err(err) => {
                spinner.error(format!("couldn't reach anthropic ({}), try again", err));
                key.clear();
            }
        }
    }
}

fn claude_model() -> String {
    let picked: &str = cliclack::select("pick a claude model")
        .item("claude-sonnet-5-5", "sonnet 5.5", "fast and smart, the default")
        .item("claude-opus-5-5", "opus 5.5", "smarter, slower, costs more")
        .item("claude-fable-5-2", "fable 5.2", "the smartest, costs the most")
        .item("claude-haiku-5-5", "haiku 5.5", "fastest and cheapest")
        .item("other", "other", "type a model id")
        .interact()
        .unwrap_or_else(|_| cancel());

    if picked != "other" {
        return picked.to_string();
    }

    let typed: String = cliclack::input("model id")
        .placeholder("like claude-sonnet-5-5")
        .interact()
        .unwrap_or_else(|_| cancel());
    typed.trim().to_string()
}

async fn openrouter() -> Config {
    let client = reqwest::Client::new();

    loop {
        let key: String = cliclack::password("openrouter api key")
            .mask('•')
            .interact()
            .unwrap_or_else(|_| cancel());

        let model: String = cliclack::input("model id")
            .placeholder("copy one from openrouter.ai/models")
            .interact()
            .unwrap_or_else(|_| cancel());

        let key = key.trim().to_string();
        let model = model.trim().to_string();

        let spinner = cliclack::spinner();
        spinner.start("checking key and model...");

        let body = json!({
            "model": model,
            "max_tokens": 5,
            "messages": [{ "role": "user", "content": "hi" }],
        });
        let res = client
            .post("https://openrouter.ai/api/v1/chat/completions")
            .bearer_auth(&key)
            .json(&body)
            .send()
            .await;

        match res {
            Ok(res) if res.status().is_success() => {
                spinner.stop("works");
                return Config {
                    provider: "openrouter".to_string(),
                    model,
                    key,
                };
            }
            Ok(res) => spinner.error(format!("that didn't work ({}), check the key and model id", res.status())),
            Err(err) => spinner.error(format!("couldn't reach openrouter ({}), try again", err)),
        }
    }
}

async fn ollama() -> Config {
    let spinner = cliclack::spinner();
    spinner.start("looking for ollama...");

    let Some(models) = ollama_models().await else {
        spinner.error("can't find ollama. open the ollama app (or run `ollama serve`) and try again");
        cancel()
    };
    if models.is_empty() {
        spinner.error("ollama has no models yet. run `ollama pull qwen3` first");
        cancel()
    }
    spinner.stop(format!("found {} models", models.len()));

    let mut menu = cliclack::select("pick a model (one that's good at tool use, like qwen3)");
    for name in &models {
        menu = menu.item(name.clone(), name, "");
    }
    let model = menu.interact().unwrap_or_else(|_| cancel());

    Config {
        provider: "ollama".to_string(),
        model,
        key: String::new(),
    }
}

async fn ollama_models() -> Option<Vec<String>> {
    let tags: Value = reqwest::get("http://localhost:11434/api/tags")
        .await
        .ok()?
        .json()
        .await
        .ok()?;

    let names = tags["models"]
        .as_array()?
        .iter()
        .filter_map(|m| m["name"].as_str().map(String::from))
        .collect();
    Some(names)
}

fn cancel<T>() -> T {
    let _ = cliclack::outro_cancel("setup cancelled");
    std::process::exit(1)
}

// preload
pub async fn warm(model: &str) {
    let spinner = cliclack::spinner();
    spinner.start(format!("loading {}...", model));

    let res = reqwest::Client::new()
        .post("http://localhost:11434/api/generate")
        .json(&json!({ "model": model, "keep_alive": "30m" }))
        .send()
        .await;

    match res {
        Ok(res) if res.status().is_success() => spinner.stop(format!("{} loaded", model)),
        Ok(res) => spinner.error(format!("couldn't load {} ({})", model, res.status())),
        Err(_) => spinner.error("can't reach ollama. open the ollama app (or run `ollama serve`)"),
    }
}
