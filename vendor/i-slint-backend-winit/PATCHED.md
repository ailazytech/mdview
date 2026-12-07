# 修改過的 i-slint-backend-winit 1.18.1

來源：crates.io 的 `i-slint-backend-winit` 1.18.1，只加了上游 PR
[slint-ui/slint#13568](https://github.com/slint-ui/slint/pull/13568)（`winitwindowadapter.rs` +33 行，
`mark_windows_update_region_dirty`）。

修的問題（只影響 Windows、軟體渲染）：視窗縮小到工作列或右下角後再打開，整個視窗沒畫出來，
滑鼠移過的地方才一塊一塊出現（像刮刮樂）。原因是 Windows 要求重畫整個視窗時，Slint 認為畫面沒變、
什麼都沒畫；修正是重畫時讀 Windows 的更新範圍（`GetUpdateRect`），標成要重畫。

## 第二個改動：捲動不撕裂（mdview 自己加的，上游沒有）

`renderer/sw.rs`：Windows 上每次把畫好的畫面貼到視窗（`present_with_damage`）之前，先呼叫 `DwmFlush()`
等 DWM 合成完。原本軟體繪圖用 GDI 直接貼，不等螢幕更新，捲動時畫面上下兩半是不同的幀，看起來像波浪（撕裂）。
2026-11-12 使用者在 Windows 實測：開了之後波浪變少，捲動不會變卡（1280×800 每幀繪圖約 6ms、等待中位數約 6ms）。
設 `MDVIEW_DWMFLUSH=0` 可以關掉，用來比較。

**Slint 1.19.0 發布後**（第一個改動的 PR 已在 2026-09-28 合併，2026-11-05 查 1.19.0 還沒發布）：第一個改動不用再帶，
但**這個資料夾要留著**，改成 1.19 版的 `i-slint-backend-winit` 再加回第二個改動（`renderer/sw.rs` 的 `wait_for_compositor`），
除非上游自己有等合成的做法。然後把 `slint`、`slint-build` 升到 1.19。

## 第三個改動：mdview 畫好才露出視窗、啟動時間點

`winitwindowadapter.rs`：Windows 顯示視窗前先用 DWM cloak 藏住（`set_cloak`），畫好第一個畫面再露出來，
第一次顯示和藏起來再叫出來都一樣；另外在顯示、畫完幾個地方呼叫 `i_slint_core::wheel_timing::startup_mark`（量啟動用）。

## 第四個改動：mdview 畫好的畫面直接貼

`renderer/sw.rs`、`lib.rs`（`expose`）、`winitwindowadapter.rs`：Windows 上軟體繪圖的緩衝（DIB）在視窗看不到時還在。
顯示視窗（第一次：顯示前已經先畫好一張；常駐叫出：藏起來前那張）和之後的 `WM_PAINT` 更新範圍，
只把緩衝貼出去，不再整窗重畫；有變的元件照原本的局部重畫畫在上面。緩衝大小不同（新緩衝）時照舊整窗重畫。
視窗還沒露出時貼圖不呼叫 `DwmFlush`。

## 第五個改動：mdview 框選時吃掉的滑鼠事件照樣記位置

`event_loop.rs`、`winitwindowadapter.rs`（`note_consumed_event`）：應用程式的事件處理回 `PreventDefault` 時（框選中的移動、放開），
後端仍更新游標位置和「按著沒有」。不更新的話，框選完原地再點一下會點在拖曳開始的地方。
