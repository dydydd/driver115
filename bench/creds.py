"""凭据读取: 环境变量 P115_COOKIE 优先, 其次 cookie.txt。

cookie.txt 被 .gitignore 排除, 克隆下来不会有; 用环境变量即可跑脚本。
"""
import os
from pathlib import Path

HERE = Path(__file__).parent


def cookie() -> str:
    env = os.environ.get("P115_COOKIE", "").strip()
    if env:
        return env
    path = HERE / "cookie.txt"
    if not path.exists():
        raise SystemExit(
            "缺少凭据: 设置环境变量 P115_COOKIE, 或把 cookie 写进 bench/cookie.txt"
        )
    return path.read_text().strip()
