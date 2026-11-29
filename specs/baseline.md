# Baseline của bản Electron

Số đo để spec `001-tauri-shell-spike` so sánh. Bản Tauri phải được đo cùng
điều kiện và cùng cách đo dưới đây.

## Kết quả

Đo ngày 2026-11-22.

| Chỉ số                                   | macOS arm64               | Windows x64 | Linux x64 |
| ---------------------------------------- | ------------------------- | ----------- | --------- |
| Bản cài `.dmg` (MB)                      | 211.8                     |             |           |
| Bản `.zip` (MB)                          | 203.9                     |             |           |
| `Freelens.app` sau khi giải nén (MB)     | 641.9                     |             |           |
| Khởi động, trung vị 3 lần (s)            | 2.37 (6.60 / 2.37 / 2.29) |             |           |
| RAM sau 60 s đứng yên, trung vị (MB RSS) | 788 (782 / 788 / 790)     |             |           |
| Số tiến trình lúc đứng yên               | 4                         |             |           |

MB của kích thước là 10^6 byte. RSS là KiB của `ps` chia 1024, như
`specs/measure-baseline.sh` tính, nên 788 thực ra là MiB.

`Freelens.app` trên macOS arm64 gồm những phần dưới đây. Cột "Bản Tauri" là
dự đoán, chưa đo.

| Thành phần                                                 | MB    | Bản Tauri                             |
| ---------------------------------------------------------- | ----- | ------------------------------------- |
| `Frameworks/Electron Framework.framework` (Chromium, Node) | 300.2 | không còn                             |
| `Resources/app.asar` (renderer, main, `node_modules`)      | 166.3 | còn renderer; phần main tuỳ kiến trúc |
| `Resources/arm64` (helm, kubectl, freelens-k8s-proxy)      | 150.8 | vẫn còn                               |
| `Resources/LICENSES.chromium.html`                         | 20.1  | không còn                             |
| Còn lại                                                    | 4.5   |                                       |

## Điều kiện

- **Bản build:** build lại từ working tree trên commit `a7f1eb25b` (gồm cả các
  thay đổi chưa commit) bằng `pnpm build && pnpm build:app`, phiên bản
  2.1.0-0. `static/build` chỉ chứa output của lần build đó.
- **Máy:** Apple M4, RAM 24 GB, macOS 27.2.1.
- **Trạng thái app:** mỗi lần chạy dùng một thư mục dữ liệu mới, không có
  cluster nào được kết nối. Tuỳ chọn `syncKubeconfigEntries` đặt sẵn là `[]`,
  nên app không đồng bộ kubeconfig, catalog rỗng, và app không đọc `~/.kube`.
- **Khởi động:** từ lúc tạo tiến trình đến khi log in dòng
  `Window "first-application-window" loaded`, kiểm tra mỗi 50 ms.
- **RAM:** tổng RSS của mọi tiến trình của lần chạy đó, 60 giây sau khi cửa sổ
  load xong. RSS tính trùng bộ nhớ dùng chung giữa các tiến trình, nên con số
  chỉ dùng để so sánh, không phải lượng RAM thật app chiếm.
- Lần chạy đầu chậm hơn hai lần sau. Có thể vì đây là lần đầu bundle vừa giải
  nén được mở (macOS kiểm tra chữ ký, Chromium tạo profile); nguyên nhân này
  chưa được kiểm chứng.

## Đo lại

```bash
specs/measure-baseline.sh freelens/dist/Freelens-<phiên bản>-arm64-mac.zip 3 60
```

Script giải nén bản zip vào một thư mục tạm, chạy app với thư mục dữ liệu riêng
nên không đụng bản Freelens đã cài, và in kích thước, thời gian khởi động, RSS
cho từng lần. Cột `kube_refs` phải bằng 0: nghĩa là app không đọc `~/.kube`.
Xoá thư mục tạm (dòng `workdir=`) sau khi đo xong, vì nó còn giữ log của app.

## Hiệu năng main

Số đo gốc cho mục tiêu "nhanh hơn với cluster lớn". Đo ngày 2026-11-22 trên
cùng máy với phần Kết quả.

### Kết quả

Mỗi lần chạy, script mở catalog, mở cluster, vào Config Maps, chọn All
Namespaces, vào Pods, rồi để app yên đến hết 60 s tính từ thao tác đầu tiên.
Ba lần ghi CPU profile của main, ba lần không ghi để đối chứng. Mỗi ô là trung
vị, trong ngoặc là ba lần đo.

| Chỉ số                                                    | Có profile                | Không profile             |
| --------------------------------------------------------- | ------------------------- | ------------------------- |
| Kết nối cluster: từ lúc bấm đến khi sidebar hiện (ms)     | 453 (434 / 453 / 458)     | 882 (882 / 946 / 446)     |
| Hàng ConfigMap đầu tiên, sau khi chọn All Namespaces (ms) | 106 (85 / 787 / 106)      | 84 (103 / 4 / 84)         |
| Hàng Pod đầu tiên, sau khi bấm Pods (ms)                  | 25 (25 / 25 / 25)         | 25 (26 / 6 / 25)          |
| CPU của main trong 60 s (s)                               | 1.98 (2.02 / 1.98 / 1.98) | 0.75 (0.75 / 0.75 / 0.64) |
| CPU của renderer (s)                                      | 1.96 (2.00 / 1.96 / 1.63) | 1.81 (1.81 / 1.99 / 1.65) |
| CPU của hai tiến trình `Freelens Helper` còn lại (s)      | 0.77 (0.77 / 0.78 / 0.69) | 0.76 (0.76 / 0.82 / 0.67) |
| CPU của freelens-k8s-proxy (s)                            | 0.06 (0.08 / 0.06 / 0.06) | 0.06 (0.10 / 0.06 / 0.06) |
| RSS của main lúc kết thúc (MB)                            | 271 (319 / 250 / 271)     | 246 (244 / 251 / 246)     |
| Tổng RSS lúc kết thúc, trừ freelens-k8s-proxy (MB)        | 715 (953 / 655 / 715)     | 715 (709 / 729 / 715)     |

CPU profile của main, ba lần có profile:

| Chỉ số                                              | Trung vị              |
| --------------------------------------------------- | --------------------- |
| JS của main bận trong 60 s (ms)                     | 185 (184 / 192 / 185) |
| Trong đó GC (ms)                                    | 39 (43 / 39 / 35)     |
| Bận từ lúc bấm cluster đến khi sidebar hiện (ms)    | 67 (65 / 78 / 67)     |
| Bận từ khi Pods hiện đến hết 60 s, khoảng 59 s (ms) | 73 (77 / 73 / 67)     |

Theo package, thời gian tự thân nằm ở V8 kể cả GC (71–90 ms), nội bộ Node
(43–64 ms), undici (13–24 ms), mã của `main.js` (6–14 ms) và mobx (7–9 ms).

Nhận xét:

- Với 3014 ConfigMap, JS của main bận khoảng 0,3% thời gian, và cả tiến trình
  main dùng 0,75 s CPU mỗi phút khi không có profiler. Renderer dùng nhiều CPU
  hơn main.
- Profiler đẩy CPU của main từ khoảng 0,75 s lên khoảng 2 s, nên so CPU với bản
  Tauri thì dùng cột "Không profile".
- Phần chênh giữa 0,75 s CPU của tiến trình main và khoảng 0,19 s JS có thể là
  việc native của tiến trình trình duyệt Electron; điều này chưa được kiểm
  chứng.

### Điều kiện

- **Bản build:** `freelens/dist/mac-arm64/Freelens.app`, phiên bản 2.1.0-0,
  cùng lần đóng gói với file zip trong `freelens/dist`.
- **Cluster:** kind v0.33.0, Kubernetes v1.37.0, một node arm64, 9 pod hệ
  thống, namespace `load` có 3000 ConfigMap (3014 tính cả các namespace khác).
- **Trạng thái app:** mỗi lần chạy dùng một thư mục dữ liệu mới, chỉ đồng bộ
  file kubeconfig của kind (`syncKubeconfigEntries`). Log không có `/.kube`,
  nghĩa là app không đọc `~/.kube`.
- **Điều khiển:** main chạy với `--inspect=5858`, app với
  `--remote-debugging-port=9223`, và Playwright điều khiển UI qua CDP trong cả
  sáu lần. Vì vậy CPU của main và renderer gồm cả phần việc của CDP.
- **Profile:** lấy mẫu mặc định của V8, khoảng 40 500 mẫu trong 60 s.
- **Thời gian:** mỗi mốc là lúc Playwright thấy phần tử, nên sai lệch tới vài
  chục ms; hai giá trị 787 ms và 4 ms của hàng ConfigMap là nhiễu kiểu này.
  Thời gian kết nối cluster chia hai nhóm, khoảng 450 ms và khoảng 900 ms,
  chưa rõ vì sao.
- **CPU:** `ps -o time` của main và các tiến trình con trực tiếp (các helper,
  freelens-k8s-proxy), lấy hiệu giữa thao tác đầu tiên và lúc kết thúc.
- **RSS:** cách tính như phần Kết quả, nhưng đo lúc cluster đang mở, và không
  tính freelens-k8s-proxy.

### Đo lại

Tạo cluster kind và 3000 ConfigMap như mục 0.4 của
`specs/tauri-port-runbook.md`, rồi chạy từ thư mục gốc của repo, với `<thư mục>`
là thư mục chứa file kubeconfig của kind:

```bash
node specs/profile-main.mjs <thư mục> <thư mục>/kind-freelens-profile.yaml "$PWD/freelens/dist/mac-arm64/Freelens.app" 60
```

```bash
node specs/analyze-profile.mjs <thư mục>/main.cpuprofile <thư mục>/marks.json
```

`NO_PROFILE=1` chạy không có profiler. Mỗi lần chạy ghi đè `main.cpuprofile`,
`marks.json` và `stdout.log` trong `<thư mục>`, nên đổi tên chúng trước lần
sau.

## Bản thử nghiệm Tauri (spec 001)

Số đo và kết luận của `specs/001-tauri-shell-spike`. Đo ngày 2026-11-22 trên
cùng máy với phần Kết quả, theo
`specs/001-tauri-shell-spike/contracts/measurement-report.md`.

### Kết quả

| Chỉ số                                         | Bản thử nghiệm                | Bản hiện tại, đo lại          | Baseline | Cổng   |
| ---------------------------------------------- | ----------------------------- | ----------------------------- | -------- | ------ |
| Bản cài `.dmg` (MB)                            | 58.0                          |                               | 211.8    | ≤ 85   |
| Khởi động, trung vị 3 lần (s)                  | 0.39 (1.65 / 0.33 / 0.39)     | 3.37 (5.57 / 3.34 / 3.37)     | 2.37     | ≤ 2.37 |
| RAM sau 60 s đứng yên, trung vị (MB RSS)       | 183 (177 / 183 / 183)         | 793 (792 / 793 / 794)         | 788      | ≤ 394  |
| Số tiến trình lúc đứng yên                     | 6                             | 5                             | 4        |        |
| Đến khi danh sách namespace hiện, trung vị (s) | 0.008 (0.008 / 0.006 / 0.016) | 0.569 (0.569 / 0.968 / 0.525) |          |        |
| RSS 60 s sau khi mở cluster, trung vị (MB)     | 151 (141 / 151 / 151)         | 849 (934 / 716 / 849)         |          |        |

- **Bản cài:** dmg nén zlib (UDZO), như bản hiện tại. Nó đóng gói kubectl và
  helm, đã kiểm tra với `freelens/binaries.lock.json`, cùng bundle renderer
  không có source map (60,9 MB chưa nén), để kích thước gần với bản port đầy
  đủ. Nó không có freelens-k8s-proxy: core tự gọi API server và giữ
  credential.
- **Ước lượng phần UI đầy đủ:** heap JavaScript của root frame bản hiện tại
  sau 60 s đứng yên là 33 MB (cả ba lần), đọc qua CDP sau khi chạy GC. Theo
  SC-008, RAM lúc đứng yên cộng ước lượng này là 183 + 33 = 216 MB, dưới
  394 MB. JavaScriptCore và V8 không dùng cùng lượng bộ nhớ cho cùng một đoạn
  code, nên đây là ước lượng, chưa phải số đo.
- **Đối chứng cách đo:** đo lại bản hiện tại bằng cách gán tiến trình theo
  responsible pid cho đúng 4 loại tiến trình của baseline, cộng một dịch vụ hệ
  thống (`SetStoreUpdateService`, 8 MB); RSS 793 so với 788 của baseline.
  Khởi động qua `open` chậm hơn chạy thẳng binary (3,37 s so với 2,37 s), nên
  0,39 s của bản thử nghiệm là con số thận trọng.
- **Tiến trình của bản thử nghiệm:** tiến trình chính, ba helper WebKit (GPU,
  WebContent, Networking), `SetStoreUpdateService` và `com.apple.audio.SandboxHelper`.
  Frame của cluster không thêm tiến trình WebContent nào.
- **Thời gian mở cluster:** bản thử nghiệm tính từ lúc tạo frame đến khi danh
  sách có trong trang, theo dòng log; bản hiện tại tính từ lúc bấm cluster đến
  khi hàng `kube-system` hiện, gồm cả kết nối và chuyển sang trang Namespaces,
  theo Playwright. Hai số chỉ so được ở độ lớn. Bản hiện tại tính cả
  freelens-k8s-proxy vào RSS.
- RSS của bản thử nghiệm khi mở cluster (151 MB) thấp hơn lúc đứng yên không
  có cluster (183 MB); nguyên nhân chưa được kiểm chứng.

### Hành vi, so với bản hiện tại

| Kiểm tra                             | Bản thử nghiệm                        | Bản hiện tại                        |
| ------------------------------------ | ------------------------------------- | ----------------------------------- |
| File kubeconfig không tồn tại        | catalog trống, thông báo nêu tên file | catalog trống, không thấy thông báo |
| File kubeconfig hỏng                 | catalog trống, thông báo nêu tên file | catalog trống, không thấy thông báo |
| Danh sách namespace                  | khớp `kubectl`, 3/3 lần               | khớp `kubectl`                      |
| Tạo namespace khi đang mở            | không đổi cho tới khi mở lại          | hiện sau 1,1 s                      |
| Cluster không truy cập được          | báo không truy cập được               | báo lỗi kết nối                     |
| Thiếu quyền liệt kê namespace        | báo thiếu quyền                       | không thấy thông báo trong 15 s     |
| Frame đọc cửa sổ chính, cluster khác | bị chặn                               |                                     |
| Credential trong response tới view   | không có                              |                                     |

Với bản hiện tại, script chỉ tìm thông báo trong vùng thông báo và chữ của
trang. Danh sách không tự cập nhật là theo thiết kế của spike: watch cần kênh
truyền liên tục của spec 002.

### Kết luận

**Đi tiếp (go).** Bản thử nghiệm đạt cả ba cổng (SC-001 đến SC-003), tổng của
SC-008 là 216 MB, dưới 394 MB, và frame của cluster trên custom scheme nạp được
và bị cô lập trên WKWebView (SC-005).

Rủi ro mang sang các spec sau:

- UI của spike rất nhỏ; renderer đầy đủ chỉ chạy được trong WKWebView sau spec
  003, nên RAM thật của bản port còn phải đo lại khi đó.
- Watch của Kubernetes chưa được thử: custom scheme trả response một lần, nên
  spec 002 phải có kênh truyền liên tục.
- `pnpm test:integration` chạy trên bản Electron đóng gói lại từ nhánh này: ba
  file test không cần cluster (preferences, command palette, extensions) đạt,
  4 test đạt và 2 bỏ qua. Bốn test KinD lỗi vì catalog không có context
  `kind-kind`: lần chạy đặt kubeconfig của kind trong một HOME tạm, nhưng app
  đọc `~/.kube` từ thư mục home của tài khoản (`os.userInfo()`), không từ biến
  `HOME`. Bốn test đó chưa được kiểm chứng (task T040 của spec 001); chạy chúng
  cần context kind trong một file thật của `~/.kube`.

### Đo lại

Build bản cài, rồi đo, từ thư mục gốc của repo:

```bash
pnpm build && pnpm --filter @freelensapp/freelens-tauri tauri:build
```

```bash
specs/001-tauri-shell-spike/measure.sh spike "$PWD/freelens-tauri/src-tauri/target/release/bundle/dmg/Freelens Spike_0.1.0_aarch64.dmg" 3 60
```

```bash
specs/001-tauri-shell-spike/measure.sh electron "$PWD/freelens/dist/mac-arm64/Freelens.app" 3 60
```

Số đo khi mở cluster cần cluster kind của mục 0.4 trong
`specs/tauri-port-runbook.md`:

```bash
specs/001-tauri-shell-spike/measure.sh spike-cluster "$PWD/freelens-tauri/src-tauri/target/release/bundle/dmg/Freelens Spike_0.1.0_aarch64.dmg" 3 60 "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
SCENARIO=namespaces node specs/profile-main.mjs <thư mục> "${TMPDIR%/}/kind-freelens-profile.yaml" "$PWD/freelens/dist/mac-arm64/Freelens.app" 60
```

## Bản Tauri với năm store (spec 007)

Số đo cho SC-006 của `specs/007-main-foundation`: thời gian khởi động khi
core nạp năm store. Đo ngày 2026-11-25 trên cùng máy với phần Kết quả.

### Kết quả

| Chỉ số                                   | Bản Tauri, năm store      | Bản thử nghiệm (spec 001) | Cổng   |
| ---------------------------------------- | ------------------------- | ------------------------- | ------ |
| Khởi động, trung vị 3 lần (s)            | 0.44 (1.47 / 0.38 / 0.44) | 0.39 (1.65 / 0.33 / 0.39) | ≤ 2.37 |
| RAM sau 60 s đứng yên, trung vị (MB RSS) | 205 (203 / 205 / 205)     | 183 (177 / 183 / 183)     | ≤ 394  |
| Số tiến trình lúc đứng yên               | 6                         | 6                         |        |

- **Dữ liệu:** năm file store của bản Electron trên máy đo, trong đó cluster
  store 150 KB, chép vào một thư mục mới cho mỗi lần chạy bằng
  `MEASURE_DATA_DIR`; bản chép được xoá sau khi đo.
- **Bản cài:** dmg 57,5 MB, build bằng `pnpm --filter @freelensapp/freelens-tauri tauri:build`
  từ commit có phase 6 của spec 007.
- RAM cao hơn bản thử nghiệm khoảng 20 MB; nguyên nhân chưa được kiểm chứng.
- `measure.sh` dừng app bằng `kill`, nên `FreelensTauriLock` còn lại trong thư
  mục của mỗi lần chạy: lần khởi động sau thấy pid đã chết và thay link đó.

### Đo lại

```bash
MEASURE_DATA_DIR=<thư mục có năm store> specs/001-tauri-shell-spike/measure.sh spike "$PWD/freelens-tauri/src-tauri/target/release/bundle/dmg/Freelens Spike_0.1.0_aarch64.dmg" 3 60
```

Không có `MEASURE_DATA_DIR`, mỗi lần chạy bắt đầu với một thư mục dữ liệu rỗng
của riêng nó, như số đo của spec 001.

## Catalog (spec 008)

Số đo cho SC-001, SC-002, SC-003, SC-006 và SC-007 của
`specs/008-main-catalog`. Đo ngày 2026-11-26 trên cùng máy với phần Kết quả,
bằng `specs/008-main-catalog/measure-catalog.mjs` và `measure.sh`.

### Kết quả

| Chỉ số                                                              | Bản Electron      | Bản Tauri, trang nhận     | Bản Tauri, lõi gửi | Cổng       |
| ------------------------------------------------------------------- | ----------------- | ------------------------- | ------------------ | ---------- |
| Thêm một context vào file sync, trung vị 5 lần (ms)                 | 1027 (1023–1032)  | 535 (531–628)             | 533 (529–626)      | ≤ Electron |
| Xoá một context, trung vị 5 lần (ms)                                | 1027 (1026–1030)  | 540 (536–625)             | 537 (532–622)      | ≤ Electron |
| Thêm một file vào folder sync, trung vị 5 lần (ms)                  | 1143 (1139–1145)  | 534 (517–569)             | 530 (515–564)      | ≤ Electron |
| Xoá một file của folder sync, trung vị 5 lần (ms)                   | 166 (165–167)     | 121 (115–190)             | 118 (113–188)      | ≤ Electron |
| Catalog thiếu cluster trong 100 lần ghi đè file                     | 0                 | 0                         |                    | 0          |
| `catalog:init` tới toàn bộ catalog 500 context, trung vị 3 lần (ms) | 19 (19 / 19 / 19) | 8 (8 / 8 / 11)            |                    | ≤ Electron |
| Khởi động với catalog 500 context, trung vị 3 lần (s)               |                   | 0.48 (0.97 / 0.46 / 0.48) |                    | ≤ 2.37     |

- **Catalog của hai bản (SC-001):** cùng một bộ file và store, hai bản gửi
  catalog bằng nhau khi so như giá trị JSON, sau khi sắp xếp: trong một folder
  sync, bản Electron liệt kê file theo thứ tự `readdir`, core theo tên. Phase
  của web link cũng bằng nhau: `available` cho link được phục vụ,
  `unavailable` cho cổng đóng. Không gói nào chứa token hay địa chỉ server
  của file (SC-008).
- **Cách đo thay đổi:** từ lúc lệnh ghi của script trả về tới lúc catalog đổi.
  Bản Electron đo lúc main gửi `catalog:items`, qua một hook cài bằng
  `--inspect-brk`. Bản Tauri đo ở hai mốc: lúc trang nhận (mark
  `catalog-<n>`, đã gồm cả kênh) và lúc lõi gửi (dòng log `Catalog: sent <n>
  entities`, cùng mốc với bản Electron). Bản Electron chờ file đứng yên 1 s,
  core chờ 500 ms. Script không đưa cửa sổ lên trước, nên cửa sổ có thể nằm
  sau cửa sổ khác trong lúc đo.
- **Cửa sổ nằm sau:** ở bản chưa sửa, khoảng 8 s sau khi tải, WebKit dừng
  trang. Một lần, trang dừng hai phút: hàng đợi của nó đóng sau 60 s và các
  catalog gửi trong lúc đó bị mất. App Nap cũng làm lõi gửi trễ 0,5–2 s
  (trung vị khi thêm context là 1082 ms). Bản Electron không bị cả hai.
  Bản cuối sửa bằng ba thay đổi (research R5 và R7):
  - lõi tắt App Nap;
  - trang của cửa sổ ẩn chỉ bị làm chậm, không bị dừng;
  - lõi gửi lại catalog cho view có hàng đợi mở lại.
- **Catalog lớn:** một file 250 context và một folder 25 file × 10 context,
  sinh ra với server và token giả. Lần đo đầu của bản Tauri là 111 ms: trang
  của bản Tauri tải xong khoảng 100 ms sau khi khởi động, lúc timer gộp vẫn
  chạy; từ đó core trả lời `catalog:init` ngay cho view hỏi (research R7).
- **Khởi động:** `MEASURE_DATA_DIR` là seed của chế độ `large-seed`: năm
  store, cluster store rỗng để core ghi 500 entry lúc khởi động, một web link
  tới cổng đóng trên `127.0.0.1`. RAM lúc đứng yên 238 / 241 / 246 MB RSS,
  `kube_refs=0` ở cả ba lần.
- **Bản cài:** dmg 57,6 MB của bản Tauri, build bằng
  `pnpm --filter @freelensapp/freelens-tauri tauri:build`; bản Electron là
  `freelens/dist/mac-arm64/Freelens.app` đã build sẵn, mã production của nó
  không đổi trong spec 008.
- **Đối chứng trên `main`:** chạy lại `dump`, `changes` và `weblinks` với bản
  Electron đóng gói từ `main`. `dump` bằng nhau với một file sync rỗng, một
  folder sync rỗng, và với `syncKubeconfigEntries: []`, nơi không bản nào có
  cluster. Trung vị của `changes` (ms), theo thứ tự Electron, Tauri trang
  nhận, Tauri lõi gửi: thêm context 1028 / 535 / 532, xoá context
  1031 / 538 / 536, thêm file 1144 / 537 / 536, xoá file 166 / 121 / 119.
  Không catalog nào thiếu cluster. Phase của web link bằng nhau. File sinh ra
  có thêm `certificate-authority-data`, `client-certificate-data` và
  `client-key-data` giả, và không gói nào chứa chúng.

### Đo lại

```bash
node specs/008-main-catalog/measure-catalog.mjs dump
```

```bash
node specs/008-main-catalog/measure-catalog.mjs changes
```

```bash
node specs/008-main-catalog/measure-catalog.mjs large
```

```bash
node specs/008-main-catalog/measure-catalog.mjs large-seed "${TMPDIR%/}/catalog-seed"
```

```bash
MEASURE_DATA_DIR="${TMPDIR%/}/catalog-seed" specs/001-tauri-shell-spike/measure.sh spike "$PWD/freelens-tauri/src-tauri/target/release/bundle/dmg/Freelens Spike_0.1.0_aarch64.dmg" 3 60
```

Script in `workdir=` của mỗi lần chạy; xoá thư mục đó sau khi đọc xong.

## Kết nối cluster (spec 009)

Số đo cho SC-002 đến SC-006, SC-001, SC-009 đến SC-011 và SC-013 của
`specs/009-main-cluster-connection`. Đo ngày 2026-11-26 trên cùng máy với phần
Kết quả, bằng `specs/009-main-cluster-connection/measure-connection.mjs`.

### Kết quả

Mỗi lần chạy, hai bản làm cùng các bước: bấm cluster của context kind, chờ
sidebar, vào Config Maps, chọn All Namespaces, vào Pods, rồi để app yên đến hết
60 s tính từ lúc bấm cluster. Mỗi ô là trung vị, trong ngoặc là các lần đo.

| Chỉ số                                                                  | Bản Electron                       | Bản Tauri                                           | Cổng       |
| ----------------------------------------------------------------------- | ---------------------------------- | --------------------------------------------------- | ---------- |
| Sidebar hiện, từ lúc bấm hoặc lúc shell sync xong, tùy mốc nào sau (ms) | 478 (496 / 468 / 478)              | 48 (56 / 34 / 48)                                   | ≤ Electron |
| Sidebar hiện, chỉ tính từ lúc bấm (ms)                                  | 478 (496 / 468 / 478)              | 903 (794 / 903 / 929), bấm khi shell sync chưa xong | ghi lại    |
| Hàng ConfigMap đầu tiên, sau khi chọn All Namespaces (ms)               | 96 (83 / 96 / 103)                 | 62 (58 / 71 / 62)                                   | ≤ Electron |
| Hàng Pod đầu tiên, sau khi bấm Pods (ms)                                | 29 (31 / 29 / 28)                  | 4 (4 / 5 / 4)                                       | ≤ Electron |
| CPU của main (Electron) hoặc lõi (Tauri) trong 60 s (s)                 | 0.75 (0.75 / 0.65 / 0.78)          | 0.11 (0.33 / 0.10 / 0.11)                           | ≤ Electron |
| Pod mới hiện trong bảng, sau khi `kubectl run` trả về, 5 lần (ms)       | 423 (1039 / 420 / 423 / 401 / 439) | 0 (0 / −2 / 5 / −2 / 0)                             |            |
| Pod biến khỏi bảng, sau khi `kubectl delete` trả về, 5 lần (ms)         | 931 (921 / 925 / 931 / 935 / 937)  | −1 (−2 / −2 / 52 / −1 / 39)                         |            |

- **Sidebar và shell sync (SC-002):** lõi chọn proxy từ môi trường của shell
  sync, như client-go của bản Electron đọc nó sau shell sync (research R2), nên
  một cluster bấm khi shell sync chưa xong chỉ kết nối khi nó xong. Kịch bản
  bấm 0,34–0,87 s sau khi app khởi động, còn shell sync của máy này mất
  1,2–1,6 s, nên dòng "từ lúc bấm" gồm phần shell sync còn lại; tính từ lúc
  shell sync xong, sidebar hiện sau 34–56 ms. Bản Electron mở cửa sổ sau shell
  sync [Inference, research R4], nên ở đó không bấm được trước lúc ấy; con số
  478 ms của nó là từ một lần bấm khi shell sync đã xong. Tính từ lúc khởi
  động, sidebar của bản Tauri hiện lúc 1,24–1,67 s. SC-002 tính từ lúc bấm
  hoặc lúc shell sync xong, tùy mốc nào sau, và theo cách đó bản Tauri đạt
  cổng; số chỉ tính từ lúc bấm được ghi lại để thấy phần chờ shell sync.
- **Bản đo:** các số của bản Tauri ở bảng trên là của dmg cuối của nhánh này.
  Ba lần đo trước, với dmg chưa chờ shell sync để chọn proxy, cho sidebar 46
  (46 / 37 / 55) ms, ConfigMap 69 ms, Pod 6 ms, CPU 0,09 s. Các số của
  `watch`, `ports` và `messages` là của dmg trước dmg cuối, khác ở cách chọn
  proxy, cách báo plugin lỗi và cách ghi `--messages-dump`; context kind dùng
  chứng chỉ client trên `127.0.0.1`, không đi qua proxy hay plugin.
- **Watch (SC-005):** ở bản Tauri, hàng của pod hiện hay biến gần như cùng lúc
  với lúc `kubectl` trả về; số âm là hàng đổi trước khi tiến trình `kubectl`
  thoát, trong sai số đọc đồng hồ của hai tiến trình. Bản Electron chậm hơn
  khoảng 0,4 s và 0,9 s; research R10 không tìm vì sao.
- **CPU:** `ps -o time` của tiến trình main bản Electron (không tính
  renderer, helper và freelens-k8s-proxy) và của tiến trình app bản Tauri,
  nơi lõi chạy (không tính các tiến trình WebContent của WebKit), từ lúc bấm
  cluster đến hết 60 s.
- **Cổng, tiến trình và watch (SC-010, SC-011):** trong lúc chạy kịch bản,
  tiến trình của bản Tauri không lắng nghe cổng TCP nào và không có tiến trình
  con (`lsof`, `pgrep -P`). API server có thêm 3 request `WATCH` đang mở
  (`apiserver_longrunning_requests`) so với trước khi app chạy; 3 s sau khi
  trang disconnect cluster (70 s sau khi bấm), số đó về 0, và vẫn không có
  cổng hay tiến trình con.

- **Tin nhắn (SC-001, SC-009, SC-013):** với context kind và bốn context làm
  ra (cổng bị từ chối, token bị từ chối, plugin lỗi, plugin chỉ có trên `PATH`
  của shell thử mà setting `shell` chỉ tới), hai bản gửi cùng dãy state, và
  cùng các cập nhật kết nối trừ ba chỗ, đều do bản Tauri không có
  freelens-k8s-proxy:
  - bản Electron gửi thêm `Authentication proxy started`;
  - bản Electron gửi các dòng log của chính proxy, như `E1126 … proxy_server.go:147]
    Error while proxying request: …`;
  - với cổng bị từ chối, câu lỗi là của lõi (`ServiceError: client error
    (Connect): tcp connect error: Connection refused (os error 61)`) thay vì của
    client-go (`dial tcp 127.0.0.1:1: connect: connection refused`), như FR-002
    cho phép.

  Context có plugin trên `PATH` của shell thử kết nối được ở cả hai bản. Không
  gói nào chứa token hay key (`credentials: none found`). Lần đo đầu tìm ra hai
  lỗi của lõi, đã sửa trước lần đo này: `--messages-dump` ghi xen các dòng của
  hai tin nhắn gửi cùng lúc, và plugin lỗi làm hỏng bước khởi động kết nối thay
  vì bước kiểm tra trạng thái, không kèm stderr của plugin.

### Điều kiện

- **Bản build:** bản Electron là `freelens/dist/mac-arm64/Freelens.app`,
  phiên bản 2.1.0-0, đóng gói ngày 2026-11-26; spec 009 không đổi mã
  production của nó. Bản Tauri là dmg của nhánh này, build bằng
  `pnpm --filter @freelensapp/freelens-tauri tauri:build`.
- **Cluster:** kind v0.33.0, Kubernetes v1.37.0, một node arm64, 9 pod hệ
  thống, namespace `load` có 3000 ConfigMap (3014 tính cả các namespace khác).
- **Trạng thái app:** mỗi lần chạy dùng một thư mục dữ liệu mới, chỉ đồng bộ
  file kubeconfig của kind (với `lists`, `watch`, `ports`) hoặc file của
  `messages`.
- **Điều khiển:** bản Electron chạy với `--remote-debugging-port`, không có
  inspector của main và không có profiler; Playwright bấm qua CDP, và một
  script cài vào trang ghi mốc bằng `MutationObserver`. Bản Tauri tự chạy kịch
  bản với `--scenario=lists` và ghi mốc qua `/api/mark`. Cả hai lấy mốc bằng
  đồng hồ của trang (`performance.timeOrigin + performance.now()`), không hỏi
  vòng.
- **So với phần Hiệu năng main:** thời gian tới sidebar của bản Electron ở đây
  (478 ms) thấp hơn số 882 ms ở đó, vì mốc lấy trong trang thay vì lúc
  Playwright thấy phần tử, và main không mở inspector.

### Đo lại

Với cluster kind và 3000 ConfigMap như mục 0.4 của
`specs/tauri-port-runbook.md`, chạy từ thư mục gốc của repo:

```bash
node specs/009-main-cluster-connection/measure-connection.mjs lists "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
node specs/009-main-cluster-connection/measure-connection.mjs watch "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
node specs/009-main-cluster-connection/measure-connection.mjs messages "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
BUILDS=tauri node specs/009-main-cluster-connection/measure-connection.mjs ports "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Script in `workdir=` của mỗi lần chạy; xoá thư mục đó sau khi đọc xong.

## Kube tools (spec 010)

Số đo cho SC-002, SC-004, SC-007 và SC-009 của `specs/010-main-kube-tools`.
Đo ngày 2026-11-27 trên cùng máy với phần Kết quả, bằng
`specs/010-main-kube-tools/measure-kube-tools.mjs`.

### Kết quả

Mỗi lần chạy, mỗi bản mở cluster kind rồi gửi từ frame của cluster hai
request `POST /api/stack`, mỗi request một ConfigMap mới, như dock Create
Resource gửi. Thời gian tính từ mốc ngay trước request đến lúc sự kiện `ADDED`
của ConfigMap tới một `kubectl get --watch` mà script mở sẵn. Mỗi ô là trung
vị của năm lần, trong ngoặc là các lần đo.

| Chỉ số                                                 | Bản Electron                      | Bản Tauri                         | Cổng       |
| ------------------------------------------------------ | --------------------------------- | --------------------------------- | ---------- |
| Lần apply đầu sau khi kết nối, tới `ADDED` (ms)        | 621 (702 / 621 / 607 / 621 / 609) | 438 (456 / 437 / 438 / 437 / 440) | ≤ Electron |
| Lần apply thứ hai, tới `ADDED` (ms)                    | 109 (104 / 109 / 196 / 110 / 104) | 98 (96 / 97 / 99 / 99 / 98)       | ≤ Electron |
| Lần apply đầu, tới khi frame nhận câu trả lời (ms)     | 624                               | 439                               | ghi lại    |
| Lần apply thứ hai, tới khi frame nhận câu trả lời (ms) | 112                               | 99                                | ghi lại    |

- **Lần apply đầu:** cả hai bản đặt kubectl đóng gói vào
  `<data>/binaries/kubectl/1.37.2/` rồi chạy thử nó, nên lần chạy đầu của file
  đó nằm trong lần apply đầu. macOS mất 440–700 ms cho lần chạy đầu của một
  file kubectl mới chép, dù chép bằng cách nào. Lần đo đầu, khi bản Tauri còn
  chép file như bản Electron, cho 713 ms (727 / 713 / 711 / 716 / 711) so với
  599 ms của bản Electron, không đạt cổng; bản Tauri bây giờ đặt một hard link
  tới kubectl đóng gói (research R6), và lần chạy đầu của link chỉ mất khoảng
  350 ms.
- **Tải kubectl (SC-004):** với một cluster Kubernetes 1.36.0 do script giả
  lập và một `downloadBinariesPath` chung, bản chạy trước tải `1.36.6` từ
  `dl.k8s.io` và bản chạy sau dùng lại file đó (inode không đổi, bản Tauri
  không ghi `Downloading kubectl` vào log), theo cả hai thứ tự. Digest của file
  là `1cf735c3…ffb623`, đúng pin của `checksums.json`.
- **Cổng (SC-009):** trong kịch bản `lists` của spec 009, tiến trình của bản
  Tauri không lắng nghe cổng nào; sau một lần apply, nó lắng nghe đúng một cổng
  trên `127.0.0.1`.
- **Credential (SC-007):** sau một lần apply, thư mục dữ liệu của bản Tauri, log
  của nó và thư mục tạm của lần chạy không chứa `client-key-data` hay
  `client-certificate-data` của kubeconfig kind, ở dạng base64 hay dạng PEM.
  Secret của lần chạy không bao giờ được ghi ra, nên phần tìm secret do test
  cargo làm.

### Điều kiện

- **Bản build:** bản Electron là `freelens/dist/mac-arm64/Freelens.app`, phiên
  bản 2.1.0-0, đóng gói ngày 2026-11-26; spec 010 không đổi file nào của nó.
  Bản Tauri là dmg của nhánh này, build bằng
  `pnpm --filter @freelensapp/freelens-tauri tauri:build`.
- **Cluster:** kind v0.33.0, Kubernetes v1.37.0, một node arm64, như phần Hiệu
  năng main; namespace `default`, ConfigMap có nhãn `freelens-measure=apply`,
  xoá sau mỗi lần chạy.
- **Trạng thái app:** mỗi lần chạy dùng một thư mục dữ liệu mới, chỉ đồng bộ
  file kubeconfig của kind (hoặc của cluster giả với `download`).
- **Điều khiển:** bản Tauri tự chạy kịch bản với `--scenario=apply` và ghi mốc
  qua `/api/mark`; bản Electron chạy với `--remote-debugging-port`, và
  Playwright gọi `fetch` trong frame của cluster sau khi ghi mốc. Mốc của cả
  hai bản và giờ của sự kiện `ADDED` đều là đồng hồ của máy.

### Đo lại

Với cluster kind như mục 0.4 của `specs/tauri-port-runbook.md`, chạy từ thư
mục gốc của repo:

```bash
node specs/010-main-kube-tools/measure-kube-tools.mjs apply "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
node specs/010-main-kube-tools/measure-kube-tools.mjs download "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
BUILDS=tauri node specs/010-main-kube-tools/measure-kube-tools.mjs ports "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
BUILDS=tauri node specs/010-main-kube-tools/measure-kube-tools.mjs secrets "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Script in `workdir=` của mỗi lần chạy; xoá thư mục đó sau khi đọc xong.

## Shell env (spec 011)

Số đo cho SC-001, SC-002, SC-006 và SC-007 của `specs/011-main-shell-env`.
Đo ngày 2026-11-28 trên cùng máy với phần Kết quả, bằng
`specs/011-main-shell-env/measure-shell-env.mjs` và test cargo
`lookup_handler_time`.

### Kết quả

Mỗi lần chạy, mỗi bản gửi `look-up-terminal-shell` từ cửa sổ chính: một lần
chuỗi rỗng không tính giờ (chờ shell sync), bảy chuỗi của research R7 mỗi
chuỗi một lần, rồi 20 lần mỗi ca default, `zsh` và `/bin/zsh`. Năm lần chạy,
tức 100 mẫu mỗi ca và mỗi bản. Thời gian tính từ trước đến sau lời gọi
request trong trang, bằng `performance.now()`.

| Ca                          | Bản Electron, trung vị (trung bình) | Bản Tauri, trung vị (trung bình) | Việc của core | Cổng (SC-002)                 |
| --------------------------- | ----------------------------------- | -------------------------------- | ------------- | ----------------------------- |
| Shell mặc định (`""`)       | 0,1 ms (0,072 ms)                   | dưới 1 ms (0,200 ms)             | 25 µs         | core ≤ trung vị Electron: đạt |
| Theo tên (`zsh`)            | 0,2 ms (0,219 ms)                   | dưới 1 ms (0,190 ms)             | 28 µs         | core ≤ trung vị Electron: đạt |
| Theo đường dẫn (`/bin/zsh`) | 0,1 ms (0,106 ms)                   | dưới 1 ms (0,160 ms)             | 12 µs         | core ≤ trung vị Electron: đạt |

- **Độ phân giải:** WebKit cho `performance.now()` độ phân giải 1 ms, Chromium
  100 µs. Phần lớn mẫu của bản Tauri là 0 ms, nên trung vị chỉ nói "dưới
  1 ms"; trung bình của 100 mẫu lượng tử hoá vẫn ước lượng được thời gian
  thật. Vòng request khoảng 1 KB của spec 002 (bảng Answer times của
  `specs/002-messaging-for-tauri/contracts/channel-list.md`) là 0,2 ms ở bản
  Electron và khoảng 1 ms ở bản Tauri với core debug; thời gian của bản Tauri
  ở đây gồm vòng đó.
- **Việc của core:** `cargo test --release --lib lookup_handler_time -- --ignored --nocapture`,
  1000 lần mỗi ca, trên `PATH` 28 mục của tiến trình test: chọn shell, đọc
  account rồi tìm file trong một `spawn_blocking`.
- **Đo trong lúc máy bận:** một lần chạy thử trong lúc `pnpm test:unit` chạy
  song song cho bản Tauri khoảng 2 ms mỗi lookup; số đó không dùng.
- **Câu trả lời (SC-001):** digest của bảy chuỗi bằng nhau ở cả năm lần chạy.
- **Môi trường login shell (SC-006):** zsh, bash, shell không tồn tại, shell
  thoát mã 1, shell không in dấu và shell treo: môi trường bản Tauri dump ra
  bằng môi trường `Shell.getEnvironment()` của bản Electron, bỏ các mục chỉ
  tên app, và cùng lý do lỗi; không còn tiến trình nào của shell treo sau giới
  hạn. Máy không cài fish. Lần đo đầu thấy `LANG` có trong môi trường bash của
  bản Tauri mà bản Electron không có; core bây giờ chạy shell trên môi trường
  của chính nó với `PATH` đã sync, như bản Electron (research R5).
- **Bí mật (SC-007):** log và thư mục dữ liệu của bản Tauri không chứa token
  giả hay `FREELENS_SC006` mà startup file export.

### Điều kiện

- **Bản build:** bản Electron là `freelens/dist/mac-arm64/Freelens.app`, phiên
  bản 2.1.0-0, đóng gói lại ngày 2026-11-28 từ output build ngày 2026-11-26;
  spec 011 không đổi file nào của nó. Bản Tauri là dmg của nhánh này, build
  bằng `pnpm --filter @freelensapp/freelens-tauri tauri:build`.
- **Trạng thái app:** mỗi lần chạy dùng một thư mục dữ liệu mới, user store có
  `syncKubeconfigEntries: []`, và cả hai bản chạy với `KUBECONFIG=""`. Mode
  `environment` thêm `HOME` và `ZDOTDIR` riêng có startup file của fixture.
- **Điều khiển:** bản Tauri tự chạy kịch bản với `--scenario=shell-lookup` và
  ghi mốc qua `/api/mark` sau request cuối; bản Electron chạy với
  `--remote-debugging-port`, và Playwright gọi `ipcRenderer.invoke` trong
  trang. Môi trường của bản Tauri đến từ `--shell-env-dump`, của bản Electron
  từ `app.evaluate` qua `_electron.launch`.

### Đo lại

Chạy từ thư mục gốc của repo, khi máy không chạy việc nặng khác:

```bash
node specs/011-main-shell-env/measure-shell-env.mjs lookup 5
```

```bash
node specs/011-main-shell-env/measure-shell-env.mjs environment
```

```bash
cd freelens-tauri/src-tauri && cargo test --release --lib lookup_handler_time -- --ignored --nocapture
```

Script in `workdir=` của mỗi lần chạy; xoá thư mục đó sau khi đọc xong.

## Terminal (spec 005)

Số đo cho SC-001, SC-003, SC-004, SC-006, SC-007 và SC-008 của
`specs/005-terminal-pty`. Đo ngày 2026-11-29 trên cùng máy với phần Kết quả,
bằng `specs/005-terminal-pty/measure-terminal.mjs`, trên cluster kind của phần
Điều kiện ở trên.

### Kết quả

**Tốc độ (SC-006),** mode `speed`, ba lần chạy mỗi bản: một terminal
standalone, 200 ký tự gõ vào, mỗi ký tự tính từ lúc gửi đến output đầu tiên
sau nó; rồi `head -c 10000000 /dev/urandom | base64` tính đến dấu kết thúc.
Thời gian đo trong trang bằng `performance.now()`, trên đường dữ liệu của
terminal, không gồm phần xterm vẽ.

| Bản      | Số ký tự | p50 echo | p95 echo | Lớn nhất | 10 MB, trung vị | Cổng (SC-006)                    |
| -------- | -------- | -------- | -------- | -------- | --------------- | -------------------------------- |
| Electron | 600      | 0,6 ms   | 1,6 ms   | 16,3 ms  | 0,51 s          |                                  |
| Tauri    | 600      | 2,0 ms   | 3,0 ms   | 23,0 ms  | 0,10 s          | p95 ≤ 50 ms; 0,20× Electron: đạt |

- Echo của bản Tauri chậm hơn khoảng 1,4 ms ở trung vị: output đi qua vòng
  poll của spec 002, còn bản Electron có WebSocket riêng. Độ phân giải
  `performance.now()` của WebKit là 1 ms.
- 10 MB nhanh hơn ở bản Tauri vì core nối output đang chờ vào một message
  (`send_appending_to`), nên trang nhận vài message lớn thay cho hàng nghìn
  frame JSON. Test `a_view_that_does_not_poll_holds_its_output_and_then_gets_all_of_it_in_order`
  của core kiểm tra output đủ và đúng thứ tự.

**Môi trường (SC-001),** mode `environment`: một terminal standalone và một
terminal của cluster kind ở mỗi bản ghi `env -0`, `kubectl get ns`,
`helm list -A` và `pwd`. Bỏ các biến contracts/environment.md cho phép khác
(`PTYPID`, `TERM_PROGRAM`, `TERM_PROGRAM_VERSION`, `KUBECONFIG`,
`KUBECACHEDIR`, `FREELENS_PROXY_TOKEN`, thư mục binary của từng bản trong
`PATH`) và biến riêng của script: hai môi trường bằng nhau, cùng output
kubectl, helm và pwd, ở cả hai loại terminal. Lần đo đầu thấy `PWD` khác:
node-pty đặt `PWD` bằng thư mục làm việc nó nhận (`/var/…`), core khi đó để
shell tự tính (`/private/var/…`); core bây giờ đặt `PWD` như node-pty.

**Vòng đời (SC-003, SC-004, SC-007, SC-008),** mode `life`: năm terminal, ba
standalone và một ở mỗi cluster của hai context trỏ cùng cluster kind; đóng
một, đổi cỡ một, reload frame của mỗi cluster, ngắt một cluster, rồi thoát app.

| Bước                       | Electron                   | Tauri                    | Giới hạn                |
| -------------------------- | -------------------------- | ------------------------ | ----------------------- |
| Đóng một tab               | shell dừng sau 0,05 s      | đã dừng khi kiểm tra     | 2 s, bốn shell còn chạy |
| `stty size` sau khi đổi cỡ | 12 ms                      | 9 ms                     | 1 s                     |
| Reload frame, output cuối  | 47 ms và 46 ms, cùng shell | 2 ms và 2 ms, cùng shell | 2 s                     |
| Ngắt một cluster           | shell dừng sau 0,05 s      | đã dừng khi kiểm tra     | 5 s, các shell khác còn |
| Thoát app                  | hết shell sau 3,00 s       | hết shell sau 0,05 s     | 5 s                     |

- Bản Tauri tự chạy các bước và đánh mốc qua `/api/mark`; script thấy mốc
  sau khi bước đã xong, nên "đã dừng khi kiểm tra" nghĩa là shell dừng trước
  lần kiểm tra đầu tiên của script.
- Bản Electron chỉ được kiểm tra sau 3 s, lúc `stop` của script kill những
  gì còn lại, nên 3,00 s là cận dưới của phép đo, không phải thời gian thật.
- Hai phút không đọc của SC-007 không đo ở đây: trang của bản Tauri luôn
  poll. Test `a_queue_closed_for_60_s_gets_connected_and_the_last_output_of_each_terminal`
  và test giữ output ở 1 MiB của core kiểm tra phần đó.

**Terminal của node (quickstart.md mục 3),** trong mode `life` của bản
Tauri: frame của mỗi cluster mở một terminal trên node của cluster kind, chạy
`hostname`, rồi đóng. Cả hai cho đúng tên node; sau khi app thoát,
`kubectl -n kube-system get pods` không còn pod `node-shell-*`. Lần chạy đầu
cho thấy `kubectl attach` không gắn được: access của spec 010 từ chối mọi
upgrade; core bây giờ chuyển tiếp upgrade như proxy của bản Electron
(research R11 của spec 005).

### Điều kiện

- **Bản build:** bản Electron là `freelens/dist/mac-arm64/Freelens.app` như ở
  phần spec 011; spec 005 chưa đổi file nào của nó khi đo. Bản Tauri là dmg
  của nhánh này, build bằng
  `pnpm --filter @freelensapp/freelens-tauri tauri:build`.
- **Trạng thái app:** mỗi lần chạy dùng một thư mục dữ liệu mới; user store
  đặt shell là `/bin/zsh` và chỉ sync kubeconfig kind của mode `environment`
  và `life`; cả hai bản chạy với `KUBECONFIG=""`, `HOME` và `ZDOTDIR` là một
  thư mục của script có `.zshrc` chỉ đặt prompt.
- **Điều khiển:** bản Tauri chạy kịch bản của `ui/terminal/scenario.ts` với
  `--scenario=terminal`; bản Electron chạy với `--remote-debugging-port`, và
  Playwright chạy cùng các bước trong trang qua WebSocket `/api` của nó, với
  token từ `ipcRenderer.invoke`.

### Đo lại

Chạy từ thư mục gốc của repo, khi máy không chạy việc nặng khác:

```bash
node specs/005-terminal-pty/measure-terminal.mjs speed 3
```

```bash
node specs/005-terminal-pty/measure-terminal.mjs environment "${TMPDIR%/}/kind-freelens-profile.yaml"
```

```bash
node specs/005-terminal-pty/measure-terminal.mjs life "${TMPDIR%/}/kind-freelens-profile.yaml"
```

Script in `workdir=` của mỗi lần chạy; xoá thư mục đó sau khi đọc xong.
