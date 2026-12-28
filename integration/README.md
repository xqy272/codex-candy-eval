# 1.4.49 · CPR 3.70.0

每项使用独立的临时数据库、回环上游和全新宿主进程。沿用下文 `run_host.py` 的 PostgreSQL、Redis 和库路径参数。将 `--cpr-dir` 指向对应起始版本。跨版本用例只注册一个 `--matrix-cpr-dir .runtime/hosts/3.70.0/codex-proxy-rs`。在 dist 准备三个新包及对应旧包，等待宿主就绪，完成每项后停止该隔离宿主。

- 公益站管理从 3.69.0 开始，使用 `--astra-fixture --catalog-padding 160000` 和 1.4.47 旧包。执行 `python3 integration/astra.py --standalone --from47`。脚本保存原配置、停用模拟公益账号、切换宿主、检查旧包停载，在原实例换包后验证五个绑定和分流。
- 三包同装从 3.70.0 开始，使用 `--astra-fixture --catalog-padding 160000` 让回环上游返回 Codex 原生目录，执行 `python3 integration/astra.py --multi`。原生页面另开全新环境，执行 `python3 integration/astra.py --browser` 和 `node integration/astra-browser.mjs`。
- 账号池分析从 3.65.0 开始，使用 `--pool-quota-fixture --cache-fixture`，按下方 1.4.48 的命令初始化模型测试 1.4.8 和模拟账号。执行 `python3 integration/insights-update.py`，脚本在 1.4.48 保存数据后切换宿主，校验并切换新包。依次执行 `node integration/insights-browser.mjs`、`python3 integration/insights-host.py 3.70.0` 和 `python3 integration/insights-removed.py`。
- 模型测试从 3.67.0 开始，使用 `--pool-quota-fixture --cache-fixture`，按下列顺序验证历史、开放消息和指纹。保持模拟上游账本独立。

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.42-x86_64-unknown-linux-gnu.tar.gz
python3 integration/switch-host.py 0 3.70.0
python3 integration/open-message.py upgrade
python3 integration/open-message.py check
node integration/open-message-browser.mjs
python3 integration/open-message.py test
```

发行后可在带 `--pool-quota-fixture` 的隔离 3.70.0 宿主上执行 `python3 integration/insights-release.py --public-github`，检查三个公开附件及其摘要。以下历史流程使用各自标签的脚本与归档。

# 1.4.47 公益站管理

在 dist 准备三个插件当前清单对应的安装包与摘要，升级场景另备对应的旧版分流包。每种场景启动一次全新的隔离宿主。以下命令从仓库根目录运行，工具路径按本机调整。

```bash
python3 integration/run_host.py --astra-fixture --catalog-padding 50000 \
  --cpr-dir .runtime/hosts/3.65.0/codex-proxy-rs \
  --postgres-bin .runtime/integration-deps/tools/usr/lib/postgresql/16/bin \
  --redis-server .runtime/integration-deps/tools/usr/bin/redis-server \
  --library-dir .runtime/integration-deps/tools/usr/lib/x86_64-linux-gnu
```

连续升级测试按顺序追加四次 --matrix-cpr-dir .runtime/hosts/VERSION/codex-proxy-rs，VERSION 依次填 3.66.0、3.67.0、3.68.0、3.69.0。待宿主就绪后执行 python3 integration/astra.py --standalone --from46 --multi --matrix 3.66.0 3.67.0 3.68.0 3.69.0。按注册顺序在同一数据库上检查宿主版本、实例绑定、分流配置、签到状态与握手。全新安装时直接更换 --cpr-dir，不传 --matrix。3.68.0 和 3.69.0 运行 astra.py 时加 --standalone，只安装公益站管理。旧版 1.4.46 升级测试从 3.65.0 至 3.67.0 任选其一启动。

看到 ready 后在另一终端选择下面一项。夹具仅用于本机空白测试环境，创建两个模拟 API Key 账号和两把临时客户端 Key。每轮结束后执行 `touch .runtime/integration/stop`，等待宿主确认清理。

- `python3 integration/astra.py` 验证新安装、无效输入、保存、过期版本拒绝、模型目录、权限、并发、流式转发、模拟拒绝和重启恢复。
- `python3 integration/astra.py --incomplete` 从未填完配置的 1.4.14 升级后启用，重复分流检查。
- `python3 integration/astra.py --upgrade` 从已设置的 1.4.14 升级，先验证原配置再重复分流检查。
- `python3 integration/astra.py --browser` 后运行 `node integration/astra-browser.mjs`。通过真实 CPR 管理页核对外链取消、手动确认重载、撤销、暂停与恢复、额度空值、请求统计、附加模型保存重载、窄屏显示和零模型调用。
- `python3 integration/astra.py --from46 --multi` 另备 1.4.46 分流包和摘要。启动夹具时使用 `--catalog-padding 160000`，检查双模型分流、授权、共享站点限额和单账号结果统计。分别模拟缺少结束事件和传输截断，核对客户端事件、出站次数与账本结果。
- `python3 integration/astra.py --standalone --limits` 核对暂停与恢复、临时限流、503 重试和并发拒绝码及出站次数。
- `python3 integration/astra.py --standalone --limits --quota` 核对暂停与恢复、额度耗尽的 429 分类、单次出站和冷却。
- `python3 integration/astra.py --isolation` 仅在全新 Linux 隔离宿主中运行。移除 HTTP，限制其余四个阶段的密钥范围。仅对本轮宿主下与新包二进制摘要一致的唯一插件子进程发送 SIGTERM，核对管理与纯自有密钥持续可用、双池请求短暂失败及自动恢复。不要与 --limits 合用。
- `python3 integration/astra.py --from17 --limits` 核对从路由绑定切换至重试绑定，模拟 503、429、同站两账号滚动限额及并发请求。选用空白夹具，确保工作目录无遗留的 astra-error 和 astra-reject 标记。
- `python3 integration/astra.py --no-http` 在隔离实例移除 HTTP 绑定，检查目录、握手和显式 HTTP/SSE 分流。

### 公益别名握手与 Codex 回退

在启用 `--catalog-padding 50000` 的宿主上执行 `python3 integration/astra.py --from16`，核对相同公益别名的握手从 101 变为 426，原模型和缺少提示的握手仍为 101，无效凭据为 401。握手期间模拟上游账本应为空。更改别名并重启后只有新别名触发 426。

给上述命令追加 `--codex-turn` 可用本地 Codex 发起一次模拟生成。先将环境变量 `FIXTURE_CODEX` 设为 Codex 可执行文件的绝对路径。跨环境时将 `FIXTURE_PYTHON` 设为启动该程序的 Python 路径，确保两个环境共享仓库且 127.0.0.1:18380 指向同一个隔离宿主。脚本只将临时宿主生成的客户端密钥通过标准输入交给子进程。子进程使用独立 CODEX_HOME，开启 WebSocket，核对模型目录、最终回答和零错误通知。主进程断言模拟公益账号只增加一笔，原账号不变。

### 大目录回归

给上面的 `run_host.py` 添加 `--catalog-padding 160000`，让每个模拟模型包含 160,000 字节的合成说明。执行 `python3 integration/astra.py --from15`，检查同一宿主、同一组账号和 Key 下，旧版普通目录成功而 Codex 目录出现 502，切换到 1.4.47 后两种目录均恢复，并验证授权隔离、原始字段和分流。仅轮询目录就绪。可改用 55000 测试加入别名后刚超过窗口的情况。使用 320000 与不带 `--from15` 的新安装路径检查更大目录。

对上一步落在忽略目录内的合成响应，运行 `python -X utf8 integration/astra-codex.py /path/to/codex --padding 160000`。该脚本启动临时回环目录，使用独立 CODEX_HOME 启动本地 app-server，仅调用初始化与可见的 model/list，断言原模型、别名及中文名。它不会使用真实服务的凭据或发送推理请求。

# 1.4.48 账号池原实例远程升级

在全新的隔离 CPR 3.65.0 中使用下方 run_host.py 加 `--pool-quota-fixture --cache-fixture`。准备 Candy 1.4.8、账号池 1.4.41 和当前发行归档。测试全池运行记录、拒绝带 Key 的复盘请求、账号质量和来源合计，并在原生页面打开复盘和脱敏摘要。核对 24 个滚动小时的计数与成功、失败和进行中结果，验证已结束账号的采购摘要。最终移除用例核对补号关联标志、原号 ID 隐私与历史缺口按日隔离。原生页面依次打开账号概况、采购与交付和技术信息。升级前保存常用范围和不回填历史的首版价格，切换后核对状态、历史聚合、低命中筛选与越界拒绝。对单个模拟账号连续刷新两次，每次从全池回读并核对时间戳，验证只增加两次模拟额度读取。使用一次性回环地址测试更换来源、预检、安装与原实例切换。另对比首版前严格计价和自动回算，核对首版数据没有改动，并验证全池汇总、单号弹窗、目录价、模拟订阅收支、单 Key 过滤、周与 5H 匹配、保存和重载历史价格、账号有效期、重置卡、旧版空期限登记、30 天摊销、超期、晚到退款、免费补号、历史汇总与 30 个滚动日加总、按日缓存复用、延迟周额度读取、历史名单排除、批量与单号交付一致性及越界拒绝、小时趋势、模型对比、速度与单 Key 越界拒绝。核对首次成功日起摊、离池账号结束日结清、晚到退款、历史价与七个本地日的收支，验证按现设置模拟与自动估算切换，检查每日汇总开关、版本冲突、清理、30 天模型筛选、重新计算与访问次数。只在测试夹具内写入模拟账号、Key、常用范围和分析设置，完成后按下文清理。

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.8-x86_64-unknown-linux-gnu.tar.gz
python3 integration/account-pool.py baseline
python3 integration/insights-update.py
node integration/insights-browser.mjs
# 退出浏览器后等待一次真实 CPR 维护周期，检查缓存推进且上游计数不变
python3 integration/insights-maintenance.py
# 仅在上述一次性回环夹具内，最后移除模拟账号 Pool H，核对留存、改名、未登记原号直接关联补号、失效版本、重复关联及正常到期显式选择
python3 integration/insights-removed.py
```

可选的发行后检查 `python3 integration/insights-release.py --public-github` 会把临时实例的两个更新来源改为项目公开仓库，通过 CPR 检查最新稳定版并核对两包，不安装。需要隔离宿主可访问 GitHub。

## 账号池分析的宿主升级检查

在上面的 3.65.0 隔离启动命令追加 `--matrix-cpr-dir .runtime/hosts/3.66.0/codex-proxy-rs --matrix-cpr-dir .runtime/hosts/3.67.0/codex-proxy-rs`。使用对应版本的官方 Linux amd64 归档，先核对 GitHub 发布摘要。在第一次执行 `node.exe integration/insights-browser.mjs` 之后、移除模拟账号之前执行以下命令。每轮检查同一实例、同一摘要、已存范围、价格、退款与三个财务时段。浏览器复查第二版价格，不重复写入。

```sh
python3 integration/switch-host.py 0 3.66.0
python3 integration/insights-host.py 3.66.0
node.exe integration/insights-browser.mjs
python3 integration/switch-host.py 1 3.67.0
python3 integration/insights-host.py 3.67.0
node.exe integration/insights-browser.mjs
```

# 1.4.8 双包与 CPR 3.65.0

每条路径单独启动下方的 `run_host.py` 临时环境，使用 `--pool-quota-fixture`，将官方 3.65.0 目录注册为唯一 `--matrix-cpr-dir`。结束时从本轮 control.json 只提取 root，在 cleanup-target.json 记录该目录与 ports 数组 [15432,16379,18380,18381]。创建 stop，等待进程退出，运行 `python3 integration/cleanup-ui.py`。控制文件、测试数据库、原始快照和数据留在忽略目录或删除，不能提交。

**旧实例。** 以官方 3.54.5 启动，先执行下列步骤。启用轮转路径最后一行用 enabled，暂停用 paused。未配置路径只运行首行和最后一行，参数改为 empty。

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.7-x86_64-unknown-linux-gnu.tar.gz
python3 integration/model-update.py seed
python3 integration/account-pool.py baseline
python3 integration/upgrade-148.py interrupt
python3 integration/upgrade-148.py paused
```

启用或未配置路径依次执行 `python3 integration/upgrade-148.py switch`、`python3 integration/switch-host.py 0 3.65.0`、`python3 integration/upgrade-148.py check`。暂停路径先切宿主，再切插件，运行 `node integration/account-pool-browser.mjs` 后再 check。interrupt 要在已记录一条 eval-slow 后替换运行实例，检查暂停原因和后续账本。测试过程中不重发未知消费任务。

**单装 Candy。** 从全新 3.65.0 启动，按顺序运行下列命令。fresh 依次运行两种模型参数、指纹、绘图和 Ciallo。最后的轮转配置仅用于验证保留的兼容接口。

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.8-x86_64-unknown-linux-gnu.tar.gz
python3 integration/model-update.py fresh
python3 integration/upgrade-148.py cancel
python3 integration/account-pool.py baseline
```

**单装分析再共存。** 从全新 3.65.0 启动，加 `--cache-fixture`。先验证无 Candy 时分析插件可单独加载，再装 Candy。检查未配置轮转的导航需在 baseline 创建轮转前运行。模型目录初次可短暂返回 502，脚本只等待目录可读。

```bash
python3 integration/insights.py alone
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.8-x86_64-unknown-linux-gnu.tar.gz
python3 integration/insights.py identify
node integration/insights-browser.mjs candy
python3 integration/account-pool.py baseline
python3 integration/insights.py refresh
python3 integration/insights.py coexist
python3 integration/switch-host.py 0 3.65.0
python3 integration/insights.py check
node integration/insights-browser.mjs legacy
```

每次用完整的新库验证归档，CPR 会拒绝同版本不同摘要的重复上传。各脚本均要求本机回环夹具。运行期间不要并行执行多个改变账本的步骤。

---

# 1.4.7 账号池、周额度和自动轮转

使用下方的隔离宿主流程。以官方 CPR 3.53.1 启动，注册 3.54.5 为唯一 `--matrix-cpr-dir`，并加 `--pool-quota-fixture`。该选项把具备周额度的合成 OAuth 账号和请求全部指向回环夹具，生成端点复用本机可用的 libzstd 解码 OAuth 请求。准备已发布的 1.4.6 和最终 1.4.7 归档，依次执行：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.6-x86_64-unknown-linux-gnu.tar.gz
python3 integration/account-pool.py upgrade
python3 integration/account-pool.py business
python3 integration/switch-host.py 0 3.54.5
python3 integration/account-pool.py later-host
node integration/account-pool-browser.mjs
```

业务夹具核对所选 Key 的范围、错峰重置、同桶历史、批量查询部分失败、轮转设置冲突和后台补位。专用组绑定的同一 Key 先走即将重置的主力，再走有余量的备用。暂停后核对成员保留。浏览器验收真实 CPR iframe 的预测键盘交互、明细和设置弹窗，以及 390px 深色与 320px 布局。结果位于 `.runtime/integration/account-pool-{native,browser}.json`。使用下方同一清理流程删除临时数据库及控制凭据。

---

# 1.4.6 指纹更新、经典鹈鹕与 CPR 3.54.5

使用下方的隔离宿主流程。以已校验的官方 CPR 3.53.1 启动，注册 3.54.5 为唯一 `--matrix-cpr-dir`，准备已发布 1.4.5 和最终 1.4.6 两份归档。依次执行：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.5-x86_64-unknown-linux-gnu.tar.gz
python3 integration/model-update.py seed
python3 integration/model-update.py upgrade
python3 integration/model-update.py business
node integration/model-update-browser.mjs
```

`seed` 保存旧 SVG 题面、草稿和两条未完成记录。`upgrade` 在原实例换包，核对状态逐项相同，旧指纹跨库补测返回冲突，旧 Ciallo 仅在明确重试后增加一次受控尝试。`business` 将同一数据库切换到 CPR 3.54.5，检查两种 GPT-6.2 名称、推理强度线协议、三样本评分、原题和 Ciallo。浏览器在原生 iframe 核对新版草稿、旧报告版本、两只本地 SVG 复用车轮和 390px 页面，查看操作对照账本。所有模型调用指向回环夹具。

验收报告位于 `.runtime/integration/model-update-native.json` 和 `model-update-browser.json`。下方清理流程适用于本次临时环境。

---

# 1.4.5 暂停记录释放队列与原实例升级

使用官方 CPR 3.53.1 创建下方说明的全新临时数据库和受控上游，不注册宿主切换目标。准备已发布的 1.4.4 和最终 1.4.5 归档，按顺序执行：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.4-x86_64-unknown-linux-gnu.tar.gz
python3 integration/paused-queue.py seed
node integration/paused-queue-browser.mjs before
python3 integration/paused-queue.py upgrade
node integration/paused-queue-browser.mjs after
python3 integration/paused-queue.py business
python3 integration/paused-queue.py capacity
```

夹具仅接受本机受控账号 A–H。seed 等待临时模型目录就绪，再写入九条真实暂停任务（含一条未知消费指纹）、旧报告、重复批次和八账号草稿。1.4.4 应显示零活动任务、余量 7/16，并拒绝八账号新批次；before 保存原生截图。upgrade 在原实例切换最终归档，逐项核对记录、草稿、冻结计划及样本，余量应立即变为 16/16，另有九条暂停记录，没有自动重放。

after 从真实页面一次提交原八账号 Ciallo，上游必须恰好收到八个固定单词请求，逐账号核对，全部旧任务仍原样。随后从记录打开整批暂停总览，验证整批停止入口和八条样本保留，并检查 390/320px 与刷新恢复。business 再回归双账号糖果、完整指纹、SVG 和不完整 Ciallo；capacity 排入十六个受控慢任务，核对满队列拒绝补测且不改写旧样本，停止后仅由明确恢复操作补一次。未知消费指纹在整个环境中必须始终只有一次上游请求。

证据在 `.runtime/integration/paused145-native.json`、`paused145-ui-before.json`、`paused145-ui-after.json` 和 `paused145-ui/`。结束前保存 cleanup-target.json 的本次临时目录与四个端口，创建 stop，等待 run_host.py 退出，再运行 cleanup-ui.py。只保留脱敏记录和受控截图，不复制控制凭据。

---

# 1.4.4 队列余量、轮询与 CPR 3.53.1

准备已发布的 1.4.3 和最终 1.4.4 归档。按下方 run_host.py 的数据库工具参数，用校验过官方摘要的 CPR 3.43.1 启动全新临时环境，并将官方 3.53.1 注册为唯一 `--matrix-cpr-dir`。按顺序执行，不并行业务与原生浏览器检查：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.3-x86_64-unknown-linux-gnu.tar.gz
python3 integration/queue-native.py seed
python3 integration/queue-native.py upgrade
python3 integration/queue-native.py business
node integration/result-report-browser.mjs 3.53.1 1.4.4
python3 integration/queue-native.py capacity
```

seed 保存旧历史、重复批次、私有草稿和未知消费样本；upgrade 保留数据库与原实例，先切换 CPR 3.53.1，再安装并切换最终包。新包的宿主范围为 `>=3.53.1, <3.54.0`；旧宿主使用原适配包，不将中间未验收 minor 版本纳入新声明。除新增的只读 capacity 投影，全部状态和旧报告逐项比较，未知消费样本不得重放。

business 完成双账号四类测试与不完整 Ciallo。浏览器核对后端余量与页面、重复糖果超额拦截和指纹名额计算，观察实际管理桥的 10 秒空闲读取窗口，并保留报告、主题、滚动、390/320px、紧凑记录和六账号 Ciallo 检查。浏览器的六次请求只指向受控上游。capacity 再用本机错误夹具填满队列，核对满队列拒绝新 ID、相同 ID 幂等核对与停止后释放 13 个名额。

前台/隐藏/运行中间隔、读取重叠、操作后再读和失败预检查另由页面测试的可控时钟覆盖；不把模拟的 visibilitychange 记为真实浏览器后台节流验收。证据在 `.runtime/integration/queue144-native.json` 和 `ui144-3.53.1/`。结束前按下方清理流程保存 `cleanup-target.json` 的临时目录与四个端口，创建 stop 并等待宿主退出，再运行 cleanup-ui.py；仅复制脱敏证据。

---

# 1.4.3 Ciallo 单词请求与紧凑历史行验收

沿用下节的官方 CPR 3.43.1 / 3.44.0 隔离环境。准备发布的 1.4.2 和最终 1.4.3 归档，按顺序执行：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.2-x86_64-unknown-linux-gnu.tar.gz
python3 integration/ui-fixes-native.py --version 1.4.3 seed
python3 integration/ui-fixes-native.py --version 1.4.3 upgrade
python3 integration/ui-fixes-native.py --version 1.4.3 business 3.43.1
node integration/result-report-browser.mjs 3.43.1 1.4.3
python3 integration/ui-fixes-native.py --version 1.4.3 switch
python3 integration/ui-fixes-native.py --version 1.4.3 business 3.44.0
node integration/result-report-browser.mjs 3.44.0 1.4.3
```

业务在每版宿主额外保存两个未完整结束的 Ciallo，核对片段可读但状态仍暂停。浏览器复用隔离数据验证分栏和旧功能，再从 UI 提交六账号 Ciallo。按新批次 ID 等待六个持久任务完成，受控账本必须恰好新增六条、每个固定账号一次，输入只有 `ciallo`。检查各账号外部摘要与执行状态、六账号历史行只占一个入口、长邮箱搜索和结果直达、窄屏、原入口焦点及刷新恢复；这些查看动作不增加请求。证据保存在 `.runtime/integration/ui143-*`，按下节停止及清理临时环境。

---

# 1.4.2 批次时间、检测报告与真实滚动验收

按 1.4.1 小节启动同样的全新临时宿主；准备已发布的 1.4.1 和最终 1.4.2 安装包。逐条运行，业务、浏览器和宿主切换不并行：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.1-x86_64-unknown-linux-gnu.tar.gz
python3 integration/ui-fixes-native.py --version 1.4.2 seed
python3 integration/ui-fixes-native.py --version 1.4.2 upgrade
python3 integration/ui-fixes-native.py --version 1.4.2 business 3.43.1
node integration/result-report-browser.mjs 3.43.1
python3 integration/ui-fixes-native.py --version 1.4.2 switch
python3 integration/ui-fixes-native.py --version 1.4.2 business 3.44.0
node integration/result-report-browser.mjs 3.44.0
```

验收使用同实例的旧批次与新受控批次。浏览器读取确切批次/任务核对日期及字重，验证真实宿主滚动与缩放时遮罩覆盖和页脚点击，检查历史直达、账号切换、两步返回、Markdown/原文、请求用量及两种窄屏。UI 验收仅查看已有结果，账本不得新增请求。受控报告和截图写入 `.runtime/integration/ui142-*`。按下节流程清理，只保留脱敏证据。

---

# 1.4.1 原生 UI 修复与 CPR 3.44.0 验收

仅使用临时本机 CPR、数据库和受控上游。准备已发布 1.4.0 与最终 1.4.1 归档、核验过的官方 3.43.1/3.44.0 发行目录；run_host.py 以 3.43.1 启动，并用 --matrix-cpr-dir 注册 3.44.0 为唯一目标。沿用下方数据库工具参数，不连接生产或真实模型。

按顺序运行，每条成功结束后再运行下一条，不并行业务与浏览器检查：

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.0-x86_64-unknown-linux-gnu.tar.gz
python3 integration/ui-fixes-native.py seed
python3 integration/ui-fixes-native.py upgrade
python3 integration/ui-fixes-native.py business 3.43.1
node integration/ui-fixes-browser.mjs 3.43.1
python3 integration/ui-fixes-native.py switch
python3 integration/ui-fixes-native.py business 3.44.0
node integration/ui-fixes-browser.mjs 3.44.0
```

seed 保留旧报告、重复批次、私有草稿和未知消费暂停样本；upgrade 在原实例换最终包并逐项核对。switch 保持同一数据库和安装实例，核对宿主升级后数据；business 在每个官方宿主上完成双账号三类测试。浏览器先检查无活动任务，再按新建批次 ID 等待六个持久任务完成，避免把旧总览的“全部完成”当成新批次完成。

浏览器每宿主实际发起六次本机受控请求，验证 Markdown、受限 MathML、原文复制、答案/请求直显、Key 搜索及 ID、长邮箱、说明浮层、历史返回、深色/柔光/自定义主题和 390/320px。弹窗不仅核对横向宽度，也核对 panel 与关闭按钮没有超出宿主可见高度；iframe 内容可能比屏幕高，使用 --plugin-viewport-height。查看、导出、切换主题、放大和刷新后账本不得新增模型调用。

报告和受控截图位于 .runtime/integration/ui141-{hostVersion}，原生业务证据在 ui141-native.json。只复制脱敏证据，不复制 control.json、数据库或原始请求头。结束时创建 .runtime/integration/stop，等 run_host.py 退出后运行 cleanup-ui.py；临时控制信息和四个监听必须清除。

---

# 1.4.0 官方 UI 与交互验收

使用 run_host.py 创建全新临时 CPR 3.39.0，注册官方 3.43.1 为唯一 matrix 目标。核对旧 1.3.1 与最终 1.4.0 归档后依次执行：

1. python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.3.1-x86_64-unknown-linux-gnu.tar.gz
2. python3 integration/native-ui.py seed
3. python3 integration/native-ui.py upgrade
4. python3 integration/native-ui.py business
5. node integration/native-ui-browser.mjs

seed 写入历史、暂停样本、重复批次和草稿后请求宿主切换；upgrade 在原实例换包并核对声明和数据。business 验证三种受控测试、补测与停止；浏览器使用最终归档的真实 iframe 发起双账号指纹，核对恰好六次本机调用，并检查不透明来源、字体、主题、SVG、浮层、刷新和 390/320px。

主题测试调用临时宿主自身的主题 Store，并比较宿主和插件的实际变量；不会改生产或读真实账号。只复制脱敏报告和夹具截图到 docs，不复制 control.json、数据库或凭据。结束时创建 .runtime/integration/stop，等待清理并确认端口释放。

---

# 1.3.1 账号名称回归

仅使用下述 run_host.py 创建的全新临时 CPR 3.39.0。将原始 1.3.0 发布包和最终 1.3.1 包放在 dist，启动隔离宿主后依次执行：

```bash
python3 integration/accounts.py
python3 integration/accounts-blank-fixture.py --postgres-bin /path/to/postgresql/16/bin \
  --library-dir /path/to/tools/usr/lib/x86_64-linux-gnu
node integration/accounts-browser.mjs before
python3 integration/accounts-upgrade.py
node integration/accounts-browser.mjs after
```

accounts.py 只创建七个本机假账号、停用其中六个并安装原始包，不创建 Key 或模型任务。accounts-blank-fixture.py 校验回环地址和 /tmp/cpr-eval-* 临时目录，再通过该临时 PostgreSQL 的本地 socket 构造空名称；它不用于生产或现有数据库。此夹具验证空名称的显示路径，不证明生产账号同样为空。

before 验证原始包的空白标签及选择刷新恢复；upgrade 在原实例切换最终包，比较完整账号快照、草稿与已有集合，所有状态声明不变；after 验证邮箱/ID 标签、真实启停、搜索、刷新、深色主题和 390px 布局。两次浏览器检查均核对受控上游模型调用账本为零。证据保存在 .runtime/integration/accounts-*.json/png，安全副本见 docs 中对应的 1.3.1 文件。结束时按下述步骤停止宿主并清理临时数据。

---

# 1.3.0 隔离 CPR 验收

仅在本机启动临时 PostgreSQL、Redis、官方 CPR 和受控 Responses 上游，不使用生产账号或真实模型。端口 18380、18381、15432、16379 运行前应空闲。退出时停止自建进程、删除临时数据库及控制凭据。

先从官方 Release 下载 CPR Linux amd64 包并核对 checksums.txt；数据库工具可通过 prepare-ubuntu-tools.sh 下载解包，不安装系统服务。从全新 3.36.0 临时库起步，按顺序注册 3.38.2、3.39.0：

```bash
python3 integration/run_host.py --cpr-dir /path/to/3.36.0/codex-proxy-rs \
  --postgres-bin /path/to/tools/usr/lib/postgresql/16/bin \
  --redis-server /path/to/tools/usr/bin/redis-server \
  --library-dir /path/to/tools/usr/lib/x86_64-linux-gnu \
  --matrix-cpr-dir /path/to/3.38.2/codex-proxy-rs \
  --matrix-cpr-dir /path/to/3.39.0/codex-proxy-rs
```

连续升级测试按顺序追加四次 --matrix-cpr-dir .runtime/hosts/VERSION/codex-proxy-rs，VERSION 依次填 3.66.0、3.67.0、3.68.0、3.69.0。待宿主就绪后执行 python3 integration/astra.py --standalone --from46 --multi --matrix 3.66.0 3.67.0 3.68.0 3.69.0。按注册顺序在同一数据库上检查宿主版本、实例绑定、分流配置、签到状态与握手。全新安装时直接更换 --cpr-dir，不传 --matrix。3.68.0 和 3.69.0 运行 astra.py 时加 --standalone，只安装公益站管理。旧版 1.4.46 升级测试从 3.65.0 至 3.67.0 任选其一启动。

看到 ready 后，在另一个终端运行。准备原始 1.2.1 发布包与当前 1.3.0 最终包到 dist，并将 workbench-matrix.py 的 hosts 目录设置为上述实际注册目录。脚本中自带目录对应本项目已有的本机发布缓存；换机器须修改它们。

```bash
python3 integration/native_client.py --baseline /path/to/1.2.1.tar.gz
python3 integration/workbench.py full 3.36.0
python3 integration/workbench-matrix.py
node integration/workbench-browser.mjs
```

native_client.py 只创建五个受控账号和测试 Key、旧包糖果报告。full 先用旧包创建暂停任务，再原实例切换当前最终归档，核对旧历史、详情、冻结计划及样本；然后验证五账号与跨批次全局上限 2、同账号互斥、快账号独立补位、两账号三次糖果、第三样本无效后只补一次、停止账号所有重复和实际 Core 租约归零、停止整个批次、未知消费不自动重放。每次构建必须在全新临时库开始；宿主不允许用同版本不同摘要覆盖已安装归档。

workbench-matrix.py 从低版本向高版本切换，在相同测试库核对各宿主上的最终归档、保留状态、目录、糖果与完整三样本指纹；再验证实际插件禁用/启用恢复、165 秒慢绘图、15 子任务达到 16 份保护上限及可选 Codex 上下文实际正文。慢绘图仅是本机夹具，先返回创建事件，165 秒后给出完整 SVG 和 usage，不调用真实模型。版本身份使用显式注册发布目录和程序 SHA-256，不依赖访问外部更新元数据的系统版本查询接口。不要将本流程用于生产或对生产库倒序降级。

浏览器脚本需要本机 Chrome 与 frontend 依赖；Windows 访问 WSL 回环可能需要相应进程权限。它核实实际宿主 iframe 禁止 localStorage，仍可通过私有状态提交双账号指纹，恰好六次受控调用；刷新恢复原批次且无新增请求，并检查完整结果复制回退、SVG 解码、明暗主题和 390px 布局。独立页面测试另验证 320px、旧 HTML、脚本与外部资源移除、内部渐变保留及已有作品对比。

报告保存在 docs/native-1.3.0-*.json；受控数据仅证明协议、持久化、调度和交互，不证明指纹识别准确率。临时控制信息与截图位于忽略的 .runtime/integration。结束时创建 .runtime/integration/stop，等待 run_host.py 退出，确认控制凭据、临时目录及四个端口均已清理。不要提交数据库、凭据或真实用户回答。

旧 business.py、lifecycle.py、optimization.py、migration.py、compatibility.py、tasks.py、pelican-*.py 及其版本报告保留历史回归，不是 1.3 默认验收入口。旧脚本关于账号数量、包名、任务或界面的假设可能与当前夹具不同；历史结果不能代替最终包验收。真实模型必须另外获得明确请求预算及凭据处理授权；没有新增授权时，不运行 real-model.py。

## 模型测试 1.4.42

用全新的隔离 CPR 3.65.0 启动 run_host.py，带上 `--pool-quota-fixture --cache-fixture` 和上文 3.66.0、3.67.0 两个矩阵目录。准备模型测试 1.4.8 和 1.4.42 两个包。仅使用模拟账号，依次执行以下命令，结束后停止隔离宿主。

```bash
python3 integration/native_client.py --baseline dist/cloudops.codex-candy-eval-1.4.8-x86_64-unknown-linux-gnu.tar.gz
python3 integration/open-message.py upgrade
python3 integration/switch-host.py 0 3.66.0
python3 integration/open-message.py check
python3 integration/switch-host.py 1 3.67.0
node.exe integration/open-message-browser.mjs
python3 integration/open-message.py test
```
