use super::*;

async fn repository(name: &str) -> Result<(PathBuf, PathBuf)> {
    let base = std::env::temp_dir().join(format!("reseam-bot-{name}-{}", std::process::id()));
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let origin = base.join("origin");
    std::fs::create_dir_all(origin.join("apps/youtube/values-de"))?;
    std::fs::create_dir_all(origin.join("apps/youtube/values"))?;
    std::fs::write(origin.join("apps/youtube/Client.kt"), "preferredClient\n")?;
    std::fs::write(
        origin.join("apps/youtube/values/strings.xml"),
        "one\nPreferred client\nthree\n",
    )?;
    std::fs::write(
        origin.join("apps/youtube/values-de/strings.xml"),
        "Preferred client\n",
    )?;
    let cancel = CancellationToken::new();
    let git = Git {
        authorization: None,
        cancel: &cancel,
    };
    git.run(&origin, &["init", "--quiet"]).await?;
    git.run(&origin, &["add", "."]).await?;
    let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    let commit = ["commit", "--quiet", "--no-gpg-sign", "-m", "first"];
    git.run(&origin, &[&identity[..], &commit[..]].concat())
        .await?;
    let tag = ["tag", "--no-sign", "-a", "v1.0.0", "-m", "v1.0.0"];
    git.run(&origin, &[&identity[..], &tag[..]].concat())
        .await?;
    Ok((base, origin))
}

fn search_for(pattern: &str, scope: Scope) -> Search {
    Search {
        repo: Repo::Patches,
        pattern: pattern.to_owned(),
        path: None,
        scope,
    }
}

#[tokio::test]
async fn searches_and_reads_only_the_fetched_release() -> Result<()> {
    let (base, origin) = repository("source").await?;
    let url = origin.to_str().context("the test path is UTF-8")?;
    fetch(&Repo::Patches.path(&base), url, "1.0.0").await?;
    let cancel = CancellationToken::new();

    assert_eq!(
        search(
            &base,
            &cancel,
            &search_for("(?i)preferred CLIENT", Scope::Names)
        )
        .await?,
        "apps/youtube/values/strings.xml:2:Preferred client"
    );
    assert_eq!(
        search(&base, &cancel, &search_for("missing", Scope::Code)).await?,
        "No matches."
    );
    assert_eq!(
        search(
            &base,
            &cancel,
            &search_for("preferred ?client", Scope::Code)
        )
        .await?,
        "apps/youtube/Client.kt:1:preferredClient\napps/youtube/values/strings.xml:2:Preferred client"
    );
    let one_file = Search {
        path: Some("apps/youtube/Client.kt".to_owned()),
        ..search_for("client", Scope::Code)
    };
    assert_eq!(
        search(&base, &cancel, &one_file).await?,
        "apps/youtube/Client.kt:1:preferredClient"
    );
    let bad_pattern = search_for("(", Scope::Code);
    assert!(search(&base, &cancel, &bad_pattern).await.is_err());
    let file = |path: &str| Read {
        repo: Repo::Patches,
        path: path.to_owned(),
        start: Some(2),
    };
    assert_eq!(
        read(&base, &cancel, &file("apps/youtube/values/strings.xml")).await?,
        "2: Preferred client\n3: three\n(3 lines in total)"
    );
    assert!(
        read(&base, &cancel, &file("../../release-version"))
            .await
            .is_err()
    );
    assert!(read(&base, &cancel, &file("/etc/passwd")).await.is_err());

    std::fs::remove_dir_all(base)?;
    Ok(())
}
