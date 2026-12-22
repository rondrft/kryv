use std::fs::{self, File};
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
    // Before package.json, which these projects also have for their front end.
    if let Some(composer) = read(folder, "composer.json") {
        return if composer.contains("\"laravel/framework\"") {
            stack("Laravel · PHP", "php artisan serve", None)
        } else {
            stack("PHP", "php -S localhost:8000", None)
        };
    }
    if is_file(folder, "manage.py") {
        return stack("Django · Python", "python manage.py runserver", None);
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
    if is_file(folder, "Cargo.toml") {
        return stack("Rust", "cargo run", None);
    }
    if is_file(folder, "pyproject.toml") || is_file(folder, "requirements.txt") {
        return stack("Python", "python main.py", None);
    }
    crate::scan::has_solution(folder)
        .then(|| stack(".NET", "dotnet run", None))
        .flatten()
}

/// A link does not count, because it could lead to a server.
fn is_file(folder: &Path, name: &str) -> bool {
    fs::symlink_metadata(folder.join(name)).is_ok_and(|entry| entry.is_file())
}

fn read(folder: &Path, name: &str) -> Option<String> {
    if !is_file(folder, name) {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(folder.join(name)).ok()?;
    file.take(MAX_MANIFEST).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn manifests_name_the_stack() {
        for (files, label) in [
            (
                &[("pom.xml", "<artifactId>spring-boot</artifactId>")][..],
                "Spring Boot · Java",
            ),
            (
                &[
                    (
                        "composer.json",
                        r#"{"require":{"laravel/framework":"^12"}}"#,
                    ),
                    ("package.json", r#"{"devDependencies":{"vite":"7"}}"#),
                ],
                "Laravel · PHP",
            ),
            (&[("composer.json", "{}")], "PHP"),
            (
                &[("manage.py", ""), ("requirements.txt", "django")],
                "Django · Python",
            ),
            (&[("requirements.txt", "flask")], "Python"),
            (
                &[("package.json", r#"{"dependencies":{"next":"16"}}"#)],
                "Next.js",
            ),
            (&[("Cargo.toml", "")], "Rust"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            for (name, text) in files {
                std::fs::write(dir.path().join(name), text).unwrap();
            }
            assert_eq!(stack(dir.path()).map(|stack| stack.label), Some(label));
        }
        assert_eq!(stack(tempfile::tempdir().unwrap().path()), None);
    }
}
