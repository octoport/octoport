use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};

const ANTHROPIC_MODEL: &str = "claude-sonnet-5-5";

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

pub async fn run() -> Config {
    println!("\nwelcome to octoport. first, pick a brain:\n");
    println!("  1. anthropic    best results, needs an api key");
    println!("  2. openrouter   lots of models, needs an api key");
    println!("  3. ollama       free and local, no key\n");

    let config = loop {
        match ask("pick 1, 2 or 3: ").as_str() {
            "1" => break anthropic().await,
            "2" => break openrouter(),
            "3" => match ollama().await {
                Some(config) => break config,
                None => std::process::exit(1),
            },
            _ => println!("type 1, 2 or 3"),
        }
    };

    save(&config);
    println!("\nsaved to ~/.octoport/config.json. run `octoport setup` any time to change it.\n");
    config
}

async fn anthropic() -> Config {
    let client = reqwest::Client::new();

    loop {
        let key = secret("anthropic api key (hidden): ");
        print!("checking... ");
        std::io::stdout().flush().unwrap();

        let body = json!({
            "model": ANTHROPIC_MODEL,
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
                println!("works");
                return Config {
                    provider: "anthropic".to_string(),
                    model: ANTHROPIC_MODEL.to_string(),
                    key,
                };
            }
            Ok(res) => println!("that key didn't work ({}), try again", res.status()),
            Err(err) => println!("couldn't reach anthropic ({}), try again", err),
        }
    }
}

fn openrouter() -> Config {
    let key = secret("openrouter api key (hidden): ");
    println!("copy a model id from openrouter.ai/models, e.g. a claude, gpt or gemini model");
    let model = ask("model id: ");

    Config {
        provider: "openrouter".to_string(),
        model,
        key,
    }
}

async fn ollama() -> Option<Config> {
    let res = reqwest::get("http://localhost:11434/api/tags").await;
    let Ok(res) = res else {
        println!("can't find ollama. open the ollama app (or run `ollama serve`) and try again.");
        return None;
    };

    let tags: Value = res.json().await.ok()?;
    let models: Vec<String> = tags["models"]
        .as_array()?
        .iter()
        .filter_map(|m| m["name"].as_str().map(|s| s.to_string()))
        .collect();

    if models.is_empty() {
        println!("ollama has no models yet. try `ollama pull qwen3` then run setup again.");
        return None;
    }

    println!("\nyour models (pick one that's good at tool use, like qwen3 or llama3.1):");
    for (i, name) in models.iter().enumerate() {
        println!("  {}. {}", i + 1, name);
    }

    let model = loop {
        let picked = ask("pick a number: ");
        match picked.parse::<usize>() {
            Ok(n) if n >= 1 && n <= models.len() => break models[n - 1].clone(),
            _ => println!("type a number from the list"),
        }
    };

    Some(Config {
        provider: "ollama".to_string(),
        model,
        key: String::new(),
    })
}

fn ask(text: &str) -> String {
    print!("{}", text);
    std::io::stdout().flush().unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    line.trim().to_string()
}

fn secret(text: &str) -> String {
    rpassword::prompt_password(text).unwrap().trim().to_string()
}
