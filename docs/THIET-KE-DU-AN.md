# Thiết kế: Dự án (bộ sách), kho sách chung, nhận sách trùng, đóng gói, dịch lại

Trạng thái: **đang làm** — bước 1 (kho sách), 2 (dự án + lệnh `du-an`), 3 (tab 2 Dự án trong `giao-dien`,
DICH-SACH.bat chạy theo dự án) xong; các bước sau làm lần lượt (mục 7).

**Người dùng đã chọn** (2026-12):
- Kho mặc định cạnh chương trình (`<pdf2pdf>/kho/`), **dời đi phải thật dễ** (`pdf2pdf kho doi-cho <thư mục>`:
  cùng ổ = đổi tên tức thì; khác ổ = chép, kiểm đủ file + byte, rồi mới xóa). Có thể có **nhiều kho**
  (`<pdf2pdf>/kho.toml`; sách mới vào kho `mac_dinh`, sách đã có được tìm ở mọi kho). Kho chứa cả `sach/` lẫn
  `du-an/` → dời kho = dời mọi thứ.
- Gói `.p2p`: hỏi mỗi lần có kèm PDF gốc không, mặc định **có**.
- Nhập gói trùng: mỗi bản dịch có thời gian (`at`) → **lấy bản mới hơn**; không có thời gian → giữ bản máy này,
  bản kia cất vào `lich-su/`.

## 0. Hiện trạng (để thiết kế bám vào)

- Tiến trình một sách: `work/<tên-rút-gọn>-<6 ký tự băm>/` (`nguon.json`, `ban-dich.json`, `nguon-scan.json`,
  `tien-do.json`, `nhat-ky.jsonl`, `tra-loi/`, `anh-scan/`…). Hiện có 34 sách, 7,2 GB.
- Băm nội dung (blake3, 16 ký tự) đã có sẵn trong `nguon.json` (`doc`) → **chuyển dữ liệu cũ không phải tách lại**.
- Vì tên thư mục có tên file, **đổi tên file thì tạo thư mục mới** (mất liên kết với bản dịch cũ, tuy đã có
  `work_dir_of` đoán theo băm khi xem). Đây là chỗ thiết kế mới sửa tận gốc.
- "Dự án" hiện = một thư mục sách có `cau-hinh.toml`; kết quả ở `<thư mục>/da-dich/`.

## 1. Ba khái niệm

| Khái niệm | Là gì | Nằm ở đâu |
|---|---|---|
| **Kho sách** (thư viện) | Mỗi sách (theo **nội dung**, không theo tên) có đúng một thư mục tiến trình. Dùng chung cho mọi dự án. | `<kho>/sach/<băm16>/` |
| **Dự án** | Một bộ sách (Mạch máu, Lồng ngực…): danh sách nguồn (nhiều thư mục, file lẻ), cài đặt dịch riêng, thống kê. | `<kho>/du-an/<id-dự-án>/` |
| **Bản dịch xuất ra** | PDF đã dịch, tổ chức theo thư mục con của dự án. | `<kho>/du-an/<id>/da-dich/<thư mục con>/X.vi.pdf` |

`<pdf2pdf>` = thư mục chương trình (`config::home_dir`, như `tai-khoan.toml`).

### Bố cục

```
pdf2pdf/
  tai-khoan.toml                 # đã có
  kho.toml                       # danh sách kho của máy (không có = một kho: kho/)
  kho/
    .ma-bam.json                 # (đường dẫn, cỡ, ngày sửa) → băm: khỏi băm lại file 1 GB
    sach/
     012086a1b2c3d4e5/           # id-sách = 16 ký tự băm nội dung (= `doc` trong nguon.json)
      sach.json                  # tên lần cuối, cỡ, các đường dẫn đã gặp, ngày thêm / lần cuối
      nguon.json  ban-dich.json  nguon-scan.json  tien-do.json  nhat-ky.jsonl
      tra-loi/  anh-scan/  ho-so-anh/
      lich-su/                   # bản sao ban-dich.json trước mỗi lần "dịch lại" (mục 5)
    du-an/
    da-1a2b3c/                   # id tự tạo; tên hiển thị trong du-an.toml
      du-an.toml                 # tên, mô tả, nguồn, cài đặt dịch (thay cau-hinh.toml của thư mục)
      da-dich/
        Mach mau/Rutherford.vi.pdf
        Mach mau/Tinh mach/....vi.pdf
      thong-ke.json              # lần chạy cuối
```

`du-an.toml` (phần mới; phần `[sach] [may] [dich]` giữ y như `cau-hinh.toml` hiện nay):

```toml
ten = "Phẫu thuật mạch máu"
mo_ta = "Bộ sách mạch máu cho nhóm"

[[nguon]]                      # một thư mục (quét cả thư mục con)
duong_dan = 'D:\Sach\Mach mau'
thu_muc_con = true

[[nguon]]                      # hoặc một file lẻ
duong_dan = 'E:\Tai ve\Rutherford 2022.pdf'

[[sach]]                       # ghi tự động khi quét: id-sách → chỗ nằm trong dự án
id = "s-012086a1b2c3d4e5"
duong_dan = 'D:\Sach\Mach mau\Rutherford.pdf'   # lần thấy cuối
nhom = "Mach mau"              # thư mục con → thư mục con trong da-dich/
bo = false                     # bỏ khỏi lần chạy (vẫn giữ trong dự án)
```

## 2. Màn hình

`giao-dien` có thêm **tab 2 "Dự án"** (ngay sau tab 1 Tài khoản AI):

```
 Dự án                       Sách  Xong  Đang dở  Chưa  Trang     Tiến độ           Lần chạy cuối
 ▶ Phẫu thuật mạch máu        12     7       3      2   18.400   ███████░░░  71%   hôm qua 22:10
   Phẫu thuật lồng ngực       21     4       1     16   31.200   ██░░░░░░░░  19%   3 ngày trước
   Hồi sức                     5     5       0      0    4.100   ██████████ 100%   —
 [N] dự án mới  [Enter] mở  [R] đổi tên  [Del] xóa (chỉ xóa dự án, không xóa kho)  [D] dịch nhiều dự án
```

- Chọn dự án → các tab 3–5 hiện như bây giờ, nhưng của dự án đó; tab "Chọn sách" thành cây thư mục con
  (nhóm) + trạng thái từng sách lấy từ kho. Thêm nguồn: kéo thả thư mục / file vào cửa sổ (đã có cơ chế kéo thả).
- Thống kê dự án: số sách theo trạng thái, trang, đoạn đã dịch / tổng, token đã dùng, ước tính còn bao lâu
  (theo tốc độ lần chạy cuối).
- **Chạy nhiều dự án** (treo máy): đánh dấu nhiều dự án → `D`. Chạy lần lượt theo thứ tự, **một hàng đợi AI
  chung** (giữ nguyên `Pool`); màn hình chạy có thêm cột "Dự án". Cũng chạy được bằng lệnh
  `pdf2pdf du-an chay <tên|id>... ` hoặc `--tat-ca`.

## 3. Nhận ra sách trùng (đổi tên, dời chỗ, ở dự án khác)

Hai mức:

1. **Trùng hẳn** — cùng băm nội dung. Đổi tên, dời thư mục, chép sang ổ khác, ở trong dự án khác: vẫn là
   cùng một thư mục kho → **không dịch lại**. Màn hình báo: "Sách này đã dịch xong (trong dự án Lồng ngực) —
   [Enter] mở bản dịch · [E] xuất bản dịch vào dự án này". Sách đang dở cũng thế: dịch tiếp đúng chỗ dở.
   Băm file 1 GB mất ~1 giây; `kho/chi-muc.json` nhớ (đường dẫn, cỡ, ngày sửa) → băm, nên quét lại thư mục gần
   như tức thì.
2. **Có thể trùng** — file khác byte nhưng cùng sách (tải lại bản khác, bị lưu lại, bị gắn thêm bìa): so
   **vân tay chữ** = số trang + băm chữ của ~20 trang đầu có chữ (lấy bằng `pdftext`, rẻ). Giống ≥ 90 % thì
   hỏi: "Giống sách X đã dịch 80 % — dùng lại bản dịch?" Đồng ý → tạo id kho mới cho file này nhưng **chép
   bản dịch theo băm chữ gốc từng đoạn** (cơ chế `s` / `adopt_moved` đã có), chỉ đoạn khác mới gửi AI.

PDF đã dịch cũng được nhận ra: khi dựng, ghi id-sách gốc vào thông tin PDF (`/Pdf2pdfSource`). Kéo một file
`.vi.pdf` (đã đổi tên) vào → biết ngay sách gốc nào, kể cả khi không thấy file gốc cạnh nó.

## 4. Đóng gói gửi người khác dịch tiếp

`[P] Đóng gói` trên một sách hoặc cả dự án → một file `.p2p` (zip):

```
goi.json                 # phiên bản, ngày, từ máy nào (không tên người, không khóa), danh sách sách
du-an.toml               # nếu đóng cả dự án: cài đặt dịch, KHÔNG có tài khoản / khóa API
sach/s-012086…/nguon.json  ban-dich.json  nguon-scan.json  tien-do.json  sach.json
sach/s-012086…/goc.pdf   # tùy chọn (❓ mặc định có hay không — file gốc có thể rất nặng / vướng bản quyền)
```

Không gói `tra-loi/`, `anh-scan/` (dựng lại được), không gói `nhat-ky.jsonl` (trừ khi chọn).

Mở gói ở máy kia (`kéo thả file .p2p` hoặc `pdf2pdf nhap goi.p2p`):
- Sách chưa có trong kho → tạo. Đã có → **gộp bản dịch**: đoạn chỉ một bên có thì lấy; hai bên đều có thì
  giữ bản của máy này, ghi bản kia vào `lich-su/` (❓ hoặc hỏi từng lần).
- Không có file gốc trong gói → sách hiện "thiếu file gốc — kéo file PDF gốc vào"; nhận đúng nhờ băm.
- Gửi trả lại: người kia đóng gói lại, máy này nhập → gộp như trên. Không cần mạng, không cần tài khoản chung.

## 5. Dịch lại một phần (trang xấu, ảnh, trang scan)

Trên một sách: `[L] Dịch lại…` mở cửa sổ:

```
 Rutherford (3.000 trang) — chọn phần cần dịch lại
 ( ) Trang:  [ 120-135, 410 ]
 ( ) Mọi trang scan                       (86 trang)
 ( ) Chữ trong hình                       (1.240 đoạn)
 ( ) Trang còn sót chữ gốc / chưa dịch    (37 trang — xem danh sách)
 ( ) Trang bị cảnh báo                    (lệch số, câu trả lời lạ, tràn khung: 52 trang)
 [x] Giữ bản cũ nếu bản mới tệ hơn (lệch số nhiều hơn)
 [Enter] dịch lại   [V] xem so sánh trước   [Esc] thôi
```

Cách làm: chép `ban-dich.json` vào `lich-su/<ngày>.json`, bỏ bản dịch các đoạn đã chọn (trang scan: bỏ cả
khối đọc từ ảnh để AI đọc lại), rồi chạy như thường — chỉ phần đó tốn token. "Trang bị cảnh báo" lấy từ
`nhat-ky.jsonl` (`lech_so`, `bat_thuong`, `tran_chu`) và quét chữ sót.

### Nguồn là file đã dịch / so sánh hai file

- Chọn **file đã dịch** (`.vi.pdf`): nhận ra sách gốc (mục 3) → mở đúng sách trong kho, đánh dấu sẵn các
  trang còn chữ gốc / chưa dịch → dịch tiếp hoặc dịch lại; bản dịch cũ (trong kho) là điểm xuất phát.
- Chọn **cả hai** (file gốc + file đã dịch): `[V] So sánh` → mỗi trang một ảnh gốc | dịch cạnh nhau trong
  `kho/<id>/so-sanh/`, kèm bảng: trang · đoạn chưa dịch · chữ gốc còn sót · cảnh báo. Trang chọn trong bảng
  → đưa thẳng vào "Dịch lại".
- File đã dịch do bản cũ làm (chưa có `/Pdf2pdfSource`): đọc lớp chữ của nó, đối chiếu từng trang với kho để
  biết trang nào còn tiếng Anh (cũng dùng cho sách dịch dở bị mất thư mục work).

## 6. Chuyển từ cách cũ (một lần, tự động, không mất gì)

1. `work/<tên>-<băm6>/` → `kho/s-<băm16>/` (băm đầy đủ lấy từ `nguon.json`). **Di chuyển trên cùng ổ** (tức
   thì), khác ổ thì chép xong mới xóa. Thư mục chưa có `nguon.json` thì băm lại file gốc nếu tìm thấy.
2. Mỗi thư mục sách có `cau-hinh.toml` đã dùng (`config::last_project` + các thư mục từng mở) → một dự án,
   `[[nguon]]` = thư mục đó; `da-dich/` cũ để nguyên tại chỗ và được chép (hoặc liên kết ❓) vào dự án.
3. DICH-SACH.bat kéo thả một thư mục / file chưa thuộc dự án nào → hỏi "Thêm vào dự án nào?" (hoặc tạo mới).
4. Giữ đọc được `work/` cũ một thời gian (nếu còn sót); `SOURCE_VERSION`, `ban-dich.json` không đổi định dạng.

## 7. Thứ tự làm (mỗi bước dùng được ngay, có test)

1. ✅ **Kho sách**: `kho/sach/<băm>/` + `.ma-bam.json` + `kho.toml` (nhiều kho, `pdf2pdf kho …`) + chuyển
   `work/` → kho (tự từng sách khi mở; `pdf2pdf kho chuyen` = cả thư mục). Đổi tên / dời sách không còn dịch lại.
   `--thu-muc` khác `work` = một kho riêng (thử, test).
2. ✅ **Dự án**: `du-an.toml`, lệnh `du-an` (tạo, thêm nguồn, liệt kê, thống kê), `sach` chạy theo dự án.
3. ✅ **Tab Dự án** trong `giao-dien` + chạy nhiều dự án (đánh dấu → F5); DICH-SACH.bat chạy `du-an chay`.
4. **Dịch lại một phần** + ghi id gốc vào PDF + nhận file đã dịch.
5. **So sánh** gốc | dịch.
6. **Đóng gói / nhập gói**.
7. **Có thể trùng** (vân tay chữ).
