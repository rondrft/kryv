use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Manifests are small; anything larger is not worth reading to choose a label.
const MAX_MANIFEST: u64 = 256 * 1024;

/// What a project is built with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stack {
    /// Name to show, such as `Spring Boot · Java`.
    pub label: &'static str,
    /// Usual command to start a project of this kind.
    pub start: &'static str,
    /// Setting the framework needs before it reads `.env` by itself.
    pub setting: Option<&'static str>,
}

const SPRING: Option<&str> = Some("spring.config.import=optional:file:.env[.properties]");

/// Guesses the stack of a project from its manifest. Only a label and a suggestion depend on it.
pub fn stack(folder: &Path) -> Option<Stack> {
    let stack = |label, start, setting| {
        Some(Stack {
            label,
            start,
            setting,
        })
    };
    if let Some(pom) = read(folder, "pom.xml") {
        return if pom.contains("spring-boot") {
            stack("Spring Boot · Java", "mvn spring-boot:run", SPRING)
        } else {
            stack("Java", "mvn exec:java", None)
        };
    }
    for name in ["build.gradle.kts", "build.gradle"] {
        if let Some(gradle) = read(folder, name) {
            return if gradle.contains("org.springframework.boot") {
                stack("Spring Boot · Gradle", r".\gradlew bootRun", SPRING)
            } else {
                stack("Gradle", r".\gradlew run", None)
            };
        }
    }
    if let Some(package) = read(folder, "package.json") {
        let label = [
            ("\"next\"", "Next.js"),
            ("\"@nestjs/core\"", "NestJS"),
            ("\"nuxt\"", "Nuxt"),
            ("\"@sveltejs/kit\"", "SvelteKit"),
            ("\"vite\"", "Vite"),
        ]
        .into_iter()
        .find_map(|(dependency, label)| package.contains(dependency).then_some(label));
        let start = if package.contains("\"dev\"") {
            "npm run dev"
        } else {
            "npm start"
        };
        return stack(label.unwrap_or("Node.js"), start, None);
    }
    if folder.join("Cargo.toml").is_file() {
        return stack("Rust", "cargo run", None);
    }
    if folder.join("pyproject.toml").is_file() || folder.join("requirements.txt").is_file() {
        return stack("Python", "python main.py", None);
    }
    crate::scan::has_solution(folder)
        .then(|| stack(".NET", "dotnet run", None))
        .flatten()
}

fn read(folder: &Path, name: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let file = File::open(folder.join(name)).ok()?;
    file.take(MAX_MANIFEST).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
