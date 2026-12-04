<!--
PR title: Conventional Commits, e.g. `feat(json): copy as compact JSON` / `fix(search): 跳到收合中的命中`
PR 標題：Conventional Commits 格式。
-->

## What changed · 改了什麼

<!-- One or two sentences. Linked issue: Closes #123 · 一兩句話；關聯的 issue 寫 Closes #123 -->

## Screenshots · 畫面

<!-- Visual change: `mdview --render` before and after · 改到畫面的話附前後對照 -->

## Checklist · 檢查

- [ ] `cargo test --release` passes · 測試通過
- [ ] Nothing new runs before the first frame (checked `MDVIEW_PERF=1` / `perf.log` if startup was touched) · 第一個畫面前沒有多做事
- [ ] No recursion on input depth or quadratic loops over input size · 沒有依輸入深度遞迴、沒有隨輸入大小變平方的迴圈
- [ ] New UI strings exist in all four languages, `docs/i18n.md` updated · 新的介面文字四語都有，對照表已更新
- [ ] `CHANGELOG.md` `[Unreleased]` updated (not needed for refactors / docs) · 更新紀錄加了一行（純重構、文件可以不用）
- [ ] Touched link handling, file loading, the handoff port or the registry → see [SECURITY.md](../SECURITY.md) · 動到連結、讀檔、交接埠、登錄檔的話，看過安全性政策
- [ ] No secrets, local paths or personal names in the diff · 沒有金鑰、本機路徑、個人名字
