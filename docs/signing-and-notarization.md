# macOS Developer ID 签名与 Apple 公证（Notarization）配置指南

公开发布 macOS 应用时，如果不经过 **Developer ID 签名 + Apple 公证**，外部用户下载双击后会触发 Gatekeeper 拦截（“无法验证开发者”）。NullShot 已完整接入本地脚本与 GitHub Actions 自动化公证流程。

---

## 1. 准备 Developer ID Application 证书

1. 需要一个有效的 **Apple Developer Program** 账号（\$99/年）。
2. 在 Xcode → `Settings` → `Accounts` → `Manage Certificates...` → 点击 `+` 创建 **Developer ID Application** 证书（或前往 [Apple Developer Certificates](https://developer.apple.com/account/resources/certificates/list) 生成并双击导入本机钥匙串）。
3. 确认证书已在钥匙串生效：
   ```bash
   security find-identity -v -p codesigning
   # 应能看到：Developer ID Application: Your Name / Org (TEAM_ID)
   ```

---

## 2. 本地一键签名 + 打 DMG + Apple 公证

### 方式 A：一次存好 Keychain 凭据（最省事）

推荐使用 **App Store Connect API Key** 或 **Apple ID + App 专用密码**（前往 [account.apple.com](https://account.apple.com) → 登录与安全 → App 专用密码生成）：

```bash
xcrun notarytool store-credentials "nullshot-notary" \
  --apple-id "your-apple-id@example.com" \
  --team-id "YOUR_TEAM_ID" \
  --password "xxxx-xxxx-xxxx-xxxx"
```

### 打包、公证并装订（Staple）

```bash
# 1. 编译、Developer ID 签名（带 Hardened Runtime + Timestamp）并生成 DMG
NULLSHOT_SIGN_ID="Developer ID Application: Your Name (YOUR_TEAM_ID)" \
  bash scripts/package-dmg.sh

# 2. 提交 Apple 公证 + 自动 Staple + Gatekeeper (spctl) 验签
NULLSHOT_NOTARY_PROFILE="nullshot-notary" \
  bash scripts/notarize-macos.sh dist/NullShot-*.dmg
```

---

## 3. 配置 GitHub Actions 自动公证发版

仓库的 `.github/workflows/release.yml` 已内置完整的 Developer ID 签名、DMG 打包与 Apple Notarization 流水线。只要在 GitHub 仓库 `Settings → Secrets and variables → Actions` 中添加以下 Secrets，以后每次 `git tag v0.3.0 && git push origin v0.3.0` 就会自动产出已公证的正式 DMG 并发布到 GitHub Releases：

| Secret 名称 | 说明 |
| --- | --- |
| `APPLE_CERT_P12_BASE64` | 导出的 `Developer ID Application` `.p12` 证书的 Base64 字符串（见下方命令） |
| `APPLE_CERT_PASSWORD` | 导出 `.p12` 时设置的保护密码 |
| `APPLE_SIGN_IDENTITY` | 证书完整名称，如 `Developer ID Application: RootFlowAI (TEAM_ID)` |
| `APPLE_ID` | Apple Developer 账号邮箱（或改用 API Key 方式） |
| `APPLE_TEAM_ID` | 10 位 Apple Team ID |
| `APPLE_APP_SPECIFIC_PASSWORD` | Apple 账户生成的 App 专用密码 |

> **改用 App Store Connect API Key（可选，优先级高于 Apple ID）**：配置 `APPLE_API_KEY_P8_BASE64`、`APPLE_API_KEY_ID`、`APPLE_API_ISSUER_ID` 即可，无需管理个人密码。

### 导出 `.p12` 并转为 Base64

1. 打开 macOS **钥匙串访问** → 选中 `Developer ID Application` 证书及展开后的私钥 → 右键「导出 2 个项目」→ 保存为 `DeveloperID.p12` 并设密码。
2. 转成单行 Base64 复制到剪贴板：
   ```bash
   base64 -i DeveloperID.p12 | tr -d '\n' | pbcopy
   ```
3. 粘贴到 GitHub Secret `APPLE_CERT_P12_BASE64` 即可。

> 若尚未配置上述 Secrets，`release.yml` 仍可正常构建并发布未公证的预览版 DMG，并在 Release Notes 中自动标注。配置好 Secrets 后无需改任何代码，下次打 Tag 自动启用全量 Developer ID 签名与 Apple 公证。
