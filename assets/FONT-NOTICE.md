# 内置中文字体

- 按 SIL Open Font License 1.1 分发 `NotoSansSC-Subset.otf`, 同时保留 `OFL.txt`.
- 保留原始字体版权: Copyright 2014-2021 Adobe (http://www.adobe.com/).
- 保留原始字体名称与版权/许可元数据. Noto 是 Google 的商标, 不以原作者名义为应用背书.
- 使用 Noto Sans CJK SC Regular 2.004 的简体中文 face, TTC index 为 2.
- 从本机 `/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc` 提取, 上游地址为 https://github.com/notofonts/noto-cjk.
- 按 Unicode 范围提取常用汉字、扩展 A、兼容汉字、中文标点、全角字符与常用符号, 覆盖动态系统提示, 不再只按源码文本裁剪.
- 保留 29,553 个原字体支持的 Unicode 字符, 不将子集当作全部 Unicode 字体; 原字体不支持的生僻扩展字仍不在覆盖范围内.
- 将齿轮显式交给 egui 已内置的 `emoji-icon-font` 字体族, 不依赖中文字体是否包含图标.
- 仅在新增超出已覆盖范围的字符时重新生成; 不新增应用运行时字体工具依赖.
- 本次生成使用系统 FontTools 4.29.1.

在已准备 FontTools 与上述原始字体的 Linux 工具环境中执行:

```bash
python3 -m fontTools.subset /usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc \
  --font-number=2 \
  --unicodes='U+0020-024F,U+2000-206F,U+2100-27FF,U+2E80-303F,U+3100-312F,U+31A0-31EF,U+3400-9FFF,U+F900-FAFF,U+FF00-FFEF' \
  --output-file=assets/NotoSansSC-Subset.otf \
  --layout-features='*' --name-IDs='*' --name-languages='*'
```
