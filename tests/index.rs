//! `find_symbol` and `search_text` against real worktrees: what moves, what is patched and what must never appear.
mod common;
use common::{Env, Mcp, sha, token};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write(root: &Path, path: &str, text: impl AsRef<[u8]>) {
    fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
    fs::write(root.join(path), text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    let out =
        Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// A task over the committed repository: its token and worktree.
fn task(env: &Env) -> (String, PathBuf) {
    let out = env.ntl(&["pack", "--yes", "--channel", "web-mcp", "sửa calc.py"]);
    assert_eq!(out.code, 0, "{}", out.json);
    let worktree = env.ntl(&["status", "--task", out.json["task_id"].as_str().unwrap()]).json["worktree"].clone();
    (token(&out.json), worktree.as_str().unwrap().into())
}

fn find(mcp: &mut Mcp, token: &str, name: &str) -> Value {
    mcp.call("find_symbol", json!({"task_token": token, "name": name})).unwrap()
}

/// `path:line:kind:match` of every definition, in the order given.
fn defs(found: &Value) -> Vec<String> {
    found["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            format!(
                "{}:{}:{}:{}",
                d["path"].as_str().unwrap(),
                d["line"],
                d["kind"].as_str().unwrap(),
                d["match"].as_str().unwrap()
            )
        })
        .collect()
}

fn paths(found: &Value, list: &str) -> Vec<String> {
    found[list].as_array().unwrap().iter().map(|d| d["path"].as_str().unwrap().to_string()).collect()
}

#[test]
fn definitions_users_and_tests_in_every_language() {
    let env = Env::ready(&[]);
    let sources = [
        ("a/lib.rs", "pub(crate) async fn zed_rs() {}\n", "zed_rs", "1:fn"),
        ("a/mod.py", "class Box:\n    async def zed_py(self):\n        pass\n", "zed_py", "2:def"),
        ("a/w.ts", "export const zedTs = (a: number) => a;\n", "zedTs", "1:const"),
        ("a/v.tsx", "class V {\n  zedMethod(a: string): void {\n  }\n}\n", "zedMethod", "2:method"),
        ("a/m.go", "package m\n\nfunc (s *S) ZedGo(x int) int {\n\treturn x\n}\n", "ZedGo", "3:func"),
        (
            "a/J.java",
            "public class J {\n    public static int zedJava(int x) {\n        return x;\n    }\n}\n",
            "zedJava",
            "2:method",
        ),
        ("a/c.c", "#include <x.h>\n\nstatic int\nhelper(void);\nint *zed_c(int x)\n{\n  return 0;\n}\n", "zed_c", "5:function"),
        ("a/h.hpp", "class ZedCpp : public Base {\n};\n", "ZedCpp", "1:class"),
        ("a/s.sh", "zed_sh() {\n  true\n}\n", "zed_sh", "1:function"),
        ("a/tool", "#!/bin/bash\nfunction zed_bare {\n  true\n}\n", "zed_bare", "2:function"),
    ];
    for (path, text, ..) in sources {
        write(&env.repo, path, text);
    }
    write(&env.repo, "a/use.py", "from mod import Box\nBox().zed_py()\nzed_python = 1\n");
    write(&env.repo, "tests/test_mod.py", "import a.mod\n");
    env.commit();
    let (t, _) = task(&env);
    let mut mcp = Mcp::start(&env);
    for (path, text, name, at) in sources {
        let found = find(&mut mcp, &t, name);
        assert_eq!(defs(&found)[0], format!("{path}:{at}:exact"), "{name}");
        assert_eq!(found["definitions"][0]["sha256"], sha(text.as_bytes()), "{name}");
    }
    // A call in a function body is not a definition.
    assert_eq!(defs(&find(&mut mcp, &t, "Box")), ["a/mod.py:1:class:exact"]);
    let found = find(&mut mcp, &t, "zed_py");
    assert_eq!(paths(&found, "users"), ["a/use.py"]);
    assert_eq!(found["users"][0]["line"], 2);
    // Named after the file that defines it, though it never says the name.
    assert_eq!(paths(&found, "tests"), ["tests/test_mod.py"]);
    // Exact, then another case, then a prefix.
    write(&env.repo, "b/order.py", "def Add_more():\n    pass\n\ndef ADD():\n    pass\n");
    env.commit();
    env.ntl(&["cancel"]);
    let (t, _) = task(&env);
    assert_eq!(
        defs(&find(&mut mcp, &t, "add")),
        ["calc.py:4:def:exact", "b/order.py:4:def:case", "b/order.py:1:def:prefix", "tests/test_calc.py:9:class:prefix"]
    );
    assert_eq!(mcp.call("find_symbol", json!({"task_token": t, "name": "a b"})), Err("SCHEMA".into()));
    mcp.close();
}

#[test]
fn renames_deletions_switches_patches_and_worktrees_stay_right() {
    let env = Env::ready(&["--write", "auto"]);
    write(&env.repo, "pkg/one.py", "def moving():\n    pass\n");
    write(&env.repo, "pkg/two.py", "def doomed():\n    pass\n");
    env.commit();
    env.git(&["checkout", "-qb", "other"]);
    write(&env.repo, "pkg/one.py", "\n\ndef branched():\n    pass\n");
    env.commit();
    env.git(&["checkout", "-q", "-"]);
    let (t, tree) = task(&env);
    let mut mcp = Mcp::start(&env);
    assert_eq!(defs(&find(&mut mcp, &t, "moving")), ["pkg/one.py:1:def:exact"]);
    assert_eq!(find(&mut mcp, &t, "moving")["files_parsed"], 0, "nothing changed, nothing is read again");

    git(&tree, &["mv", "pkg/one.py", "pkg/renamed.py"]);
    let found = find(&mut mcp, &t, "moving");
    assert_eq!((defs(&found), found["files_parsed"].as_u64()), (vec!["pkg/renamed.py:1:def:exact".to_string()], Some(0)));
    git(&tree, &["rm", "-q", "pkg/two.py"]);
    assert!(defs(&find(&mut mcp, &t, "doomed")).is_empty());
    fs::remove_file(tree.join("pkg/renamed.py")).unwrap();
    assert!(defs(&find(&mut mcp, &t, "moving")).is_empty(), "deleted on disk only");

    git(&tree, &["checkout", "-qf", "--detach", "other"]);
    assert_eq!(defs(&find(&mut mcp, &t, "branched")), ["pkg/one.py:3:def:exact"]);
    assert!(defs(&find(&mut mcp, &t, "moving")).is_empty());
    assert_eq!(defs(&find(&mut mcp, &t, "doomed")), ["pkg/two.py:1:def:exact"]);

    // The next task has a worktree of its own, on the first branch, and shares the cache.
    env.ntl(&["cancel"]);
    let (second, _) = task(&env);
    assert_eq!(defs(&find(&mut mcp, &second, "moving")), ["pkg/one.py:1:def:exact"]);
    assert!(defs(&find(&mut mcp, &second, "branched")).is_empty());

    // A patch changes one file and creates another; neither is committed.
    let calc = sha(&fs::read(env.repo.join("calc.py")).unwrap());
    let changes = json!([
        {"path": "calc.py", "old_sha256": calc,
            "diff": "@@ -4,3 +4,3 @@\n-def add(a, b):\n+def total(a, b):\n     \"\"\"Trả về a + b.\"\"\"\n     return a + abs(b)\n"},
        {"path": "pkg/new.py", "old_sha256": null, "diff": "@@ -0,0 +1,2 @@\n+def created():\n+    pass\n"}]);
    let proposal =
        mcp.call("propose_patch", json!({"task_token": second, "request_id": "p", "summary": "s", "changes": changes})).unwrap();
    let apply = json!({"task_token": second, "request_id": "a", "patch_sha256": proposal["patch_sha256"]});
    mcp.call("apply_approved_patch", apply).unwrap();
    assert_eq!(defs(&find(&mut mcp, &second, "total")), ["calc.py:4:def:exact"]);
    assert_eq!(defs(&find(&mut mcp, &second, "add")), ["tests/test_calc.py:9:class:prefix"]);
    assert_eq!(defs(&find(&mut mcp, &second, "created")), ["pkg/new.py:1:def:exact"]);
    // A later worktree sees nothing of what the patch did in this one.
    env.ntl(&["cancel"]);
    let (third, _) = task(&env);
    assert_eq!(defs(&find(&mut mcp, &third, "add"))[0], "calc.py:4:def:exact");
    assert!(defs(&find(&mut mcp, &third, "created")).is_empty());
    mcp.close();
}

#[test]
fn secrets_and_ignored_files_never_appear() {
    let env = Env::ready(&[]);
    let secret = format!("def hidden():\n    return 'ghp_{}'\n", "a1B2".repeat(9));
    write(&env.repo, "keys.py", &secret);
    write(&env.repo, ".env.py", "def hidden():\n    pass\n");
    write(&env.repo, "big.py", "def hidden():\n    pass\n".repeat(30_000));
    write(&env.repo, ".gitignore", "private.py\n");
    write(&env.repo, "private.py", "def hidden():\n    pass\n");
    write(&env.repo, "ok.py", "def shown():\n    hidden()\n");
    env.git(&["add", "-A"]);
    env.git(&["add", "-f", ".env.py"]);
    env.git(&["commit", "-qm", "more"]);
    let (t, tree) = task(&env);
    write(&tree, "private.py", "def hidden():\n    pass\n");
    let mut mcp = Mcp::start(&env);
    for _ in 0..2 {
        let found = find(&mut mcp, &t, "hidden");
        assert!(defs(&found).is_empty(), "{found}");
        assert_eq!(paths(&found, "users"), ["ok.py"]);
    }
    // A secret written into a file after it was indexed closes that file too.
    assert_eq!(defs(&find(&mut mcp, &t, "shown")), ["ok.py:1:def:exact"]);
    write(&tree, "ok.py", format!("def shown():\n    pass\n{secret}"));
    let found = find(&mut mcp, &t, "shown");
    assert!(defs(&found).is_empty() && paths(&found, "users").is_empty(), "{found}");
    mcp.close();
}

#[test]
fn a_damaged_cache_is_rebuilt_and_concurrent_callers_agree() {
    let env = Env::ready(&[]);
    for i in 0..200 {
        write(&env.repo, &format!("src/m{i}.py"), format!("def shared_{i}():\n    pass\n"));
    }
    env.commit();
    let (t, _) = task(&env);
    let answers: Vec<Vec<String>> = std::thread::scope(|scope| {
        let callers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut mcp = Mcp::start(&env);
                    let found = defs(&find(&mut mcp, &t, "shared_150"));
                    mcp.close();
                    found
                })
            })
            .collect();
        callers.into_iter().map(|c| c.join().unwrap()).collect()
    });
    assert!(answers.iter().all(|a| a == &["src/m150.py:1:def:exact"]), "{answers:?}");
    let cache = fs::read_dir(env.dir.join("cache/ntl/index")).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    assert_eq!(cache.len(), 1, "no temporary files are left");
    let good = fs::read(&cache[0]).unwrap();
    let mut flipped = good.clone();
    *flipped.last_mut().unwrap() ^= 1;
    let mut mcp = Mcp::start(&env);
    for damaged in [&b"\xff\xfe rubbish"[..], &good[..good.len() / 2], &flipped, b""] {
        fs::write(&cache[0], damaged).unwrap();
        let found = find(&mut mcp, &t, "shared_150");
        assert_eq!(defs(&found), ["src/m150.py:1:def:exact"]);
        assert!(found["files_parsed"].as_u64().unwrap() >= 200);
        assert_eq!(find(&mut mcp, &t, "shared_150")["files_parsed"], 0);
    }
    mcp.close();
}

/// What reading every shareable file in turn would answer: the matches, and the withheld files that hold the text.
fn plain_scan(mcp: &mut Mcp, t: &str, tree: &Path, needle: &str, prefix: &str) -> (Vec<Value>, usize) {
    let listed = mcp.call("list_files", json!({"task_token": t, "prefix": prefix})).unwrap();
    assert!(listed["next_offset"].is_null());
    let (mut matches, mut withheld) = (vec![], 0);
    for path in listed["files"].as_array().unwrap() {
        let path = path.as_str().unwrap();
        match mcp.call("read_slice", json!({"task_token": t, "path": path})) {
            Ok(slice) => {
                assert!(slice["next_line"].is_null());
                for (i, line) in slice["text"].as_str().unwrap().lines().enumerate().filter(|(_, l)| l.contains(needle)) {
                    matches.push(json!({"path": path, "line": i + 1, "text": line.trim_end()}));
                }
            }
            Err(_) => {
                let bytes = fs::read(tree.join(path)).unwrap_or_default();
                withheld += usize::from(bytes.windows(needle.len()).any(|w| w == needle.as_bytes()));
            }
        }
    }
    (matches, withheld)
}

#[test]
fn search_answers_like_a_plain_scan_of_every_file() {
    let env = Env::ready(&[]);
    for (i, path) in ["z.txt", "a/b.txt", "a.txt", "a-b/c.txt", "B.txt", "thư mục/tệp có dấu.txt"].iter().enumerate() {
        write(&env.repo, path, format!("needle {i}\r\nnone\n  needle again   \n-e *needle*.[x]\n").repeat(4));
    }
    write(&env.repo, "bin.dat", b"needle\0\x01");
    write(&env.repo, "latin1.txt", b"needle \xe9\n");
    write(&env.repo, "keys.txt", format!("needle ghp_{}\n", "a1B2".repeat(9)));
    write(&env.repo, "huge.txt", "needle\n".repeat(90_000));
    write(&env.repo, ".env", "needle\n");
    std::os::unix::fs::symlink("a.txt", env.repo.join("link.txt")).unwrap();
    env.commit();
    let (t, tree) = task(&env);
    // Uncommitted work in the worktree counts, staged or not.
    write(&tree, "z.txt", "changed needle\n".repeat(20));
    write(&tree, "added.txt", "needle in a new file\n");
    git(&tree, &["add", "--intent-to-add", "added.txt"]);
    fs::remove_file(tree.join("B.txt")).unwrap();
    let mut mcp = Mcp::start(&env);
    for (needle, prefix) in [("needle", ""), ("-e *needle*.[x]", ""), ("needle", "a"), ("again   ", "a/"), ("absent", "")] {
        let (expected, withheld) = plain_scan(&mut mcp, &t, &tree, needle, prefix);
        let (mut got, mut offset, mut skipped) = (vec![], 0, 0);
        loop {
            let args = json!({"task_token": t, "text": needle, "prefix": prefix, "offset": offset});
            let page = mcp.call("search_text", args).unwrap();
            got.extend(page["matches"].as_array().unwrap().clone());
            skipped = skipped.max(page["files_not_searched"].as_u64().unwrap() as usize);
            match page["next_offset"].as_u64() {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(got, expected, "{needle:?} under {prefix:?}");
        assert_eq!(skipped, withheld, "{needle:?} under {prefix:?}");
    }
    mcp.close();
}
