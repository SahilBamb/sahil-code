import * as vscode from 'vscode';

interface ClawConfig {
    serverUrl: string;
    autoApproveReadOnly: boolean;
    showDiffPreview: boolean;
}

interface JsonRpcRequest {
    jsonrpc: '2.0';
    id: number;
    method: string;
    params?: unknown;
}

interface JsonRpcResponse {
    jsonrpc: '2.0';
    id: number | null;
    result?: unknown;
    error?: { code: number; message: string };
}

interface ToolCallItem {
    name: string;
    input: string;
    status: 'pending' | 'approved' | 'denied' | 'complete';
}

let sessionId: string | undefined;
let requestId = 0;

function getConfig(): ClawConfig {
    const config = vscode.workspace.getConfiguration('claw');
    return {
        serverUrl: config.get('serverUrl', 'http://localhost:8080'),
        autoApproveReadOnly: config.get('autoApproveReadOnly', true),
        showDiffPreview: config.get('showDiffPreview', true),
    };
}

async function sendJsonRpc(method: string, params?: unknown): Promise<JsonRpcResponse> {
    const config = getConfig();
    const request: JsonRpcRequest = {
        jsonrpc: '2.0',
        id: ++requestId,
        method,
        params,
    };

    const response = await fetch(`${config.serverUrl}/rpc`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(request),
    });

    return response.json() as Promise<JsonRpcResponse>;
}

class ChatPanelProvider implements vscode.WebviewViewProvider {
    private _view?: vscode.WebviewView;

    constructor(private readonly _extensionUri: vscode.Uri) {}

    resolveWebviewView(view: vscode.WebviewView): void {
        this._view = view;
        view.webview.options = { enableScripts: true };
        view.webview.html = this._getHtml();

        view.webview.onDidReceiveMessage(async (message: { type: string; text?: string }) => {
            if (message.type === 'send' && message.text) {
                await this._handleUserMessage(message.text);
            }
        });
    }

    private async _handleUserMessage(text: string): Promise<void> {
        if (!sessionId) {
            const resp = await sendJsonRpc('initialize', {
                workspacePath: vscode.workspace.workspaceFolders?.[0]?.uri.fsPath,
            });
            if (resp.result && typeof resp.result === 'object') {
                sessionId = (resp.result as { sessionId: string }).sessionId;
            }
        }

        const resp = await sendJsonRpc('claw/sendMessage', {
            sessionId,
            message: text,
        });

        if (resp.error) {
            this._postMessage({ type: 'error', text: resp.error.message });
        } else if (resp.result) {
            this._postMessage({ type: 'response', data: resp.result });
        }
    }

    private _postMessage(message: unknown): void {
        this._view?.webview.postMessage(message);
    }

    private _getHtml(): string {
        return `<!DOCTYPE html>
<html>
<head>
<style>
body { font-family: var(--vscode-font-family); padding: 8px; margin: 0; }
#messages { overflow-y: auto; max-height: calc(100vh - 80px); }
.msg { margin: 8px 0; padding: 8px; border-radius: 6px; }
.user { background: var(--vscode-input-background); }
.assistant { background: var(--vscode-editor-background); border: 1px solid var(--vscode-panel-border); }
#input-area { display: flex; gap: 4px; margin-top: 8px; }
#input { flex: 1; padding: 6px; border: 1px solid var(--vscode-input-border);
         background: var(--vscode-input-background); color: var(--vscode-input-foreground);
         border-radius: 4px; }
button { padding: 6px 12px; background: var(--vscode-button-background);
         color: var(--vscode-button-foreground); border: none; border-radius: 4px; cursor: pointer; }
</style>
</head>
<body>
<div id="messages"></div>
<div id="input-area">
  <input id="input" placeholder="Ask claw..." />
  <button onclick="send()">Send</button>
</div>
<script>
const vscode = acquireVsCodeApi();
const messagesEl = document.getElementById('messages');
const inputEl = document.getElementById('input');

function send() {
  const text = inputEl.value.trim();
  if (!text) return;
  addMessage('user', text);
  vscode.postMessage({ type: 'send', text });
  inputEl.value = '';
}

inputEl.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') send();
});

function addMessage(role, text) {
  const div = document.createElement('div');
  div.className = 'msg ' + role;
  div.textContent = text;
  messagesEl.appendChild(div);
  messagesEl.scrollTop = messagesEl.scrollHeight;
}

window.addEventListener('message', (event) => {
  const msg = event.data;
  if (msg.type === 'response' && msg.data) {
    addMessage('assistant', msg.data.assistant_text || JSON.stringify(msg.data));
  } else if (msg.type === 'error') {
    addMessage('assistant', 'Error: ' + msg.text);
  }
});
</script>
</body>
</html>`;
    }
}

class ToolCallTreeProvider implements vscode.TreeDataProvider<ToolCallItem> {
    private _items: ToolCallItem[] = [];
    private _onDidChangeTreeData = new vscode.EventEmitter<ToolCallItem | undefined>();
    readonly onDidChangeTreeData = this._onDidChangeTreeData.event;

    getTreeItem(element: ToolCallItem): vscode.TreeItem {
        const item = new vscode.TreeItem(element.name);
        const statusIcon = element.status === 'complete' ? '✓'
            : element.status === 'approved' ? '→'
            : element.status === 'denied' ? '✗'
            : '?';
        item.description = `${statusIcon} ${element.input.substring(0, 50)}`;
        return item;
    }

    getChildren(): ToolCallItem[] {
        return this._items;
    }

    addToolCall(name: string, input: string): void {
        this._items.push({ name, input, status: 'pending' });
        this._onDidChangeTreeData.fire(undefined);
    }

    updateStatus(index: number, status: ToolCallItem['status']): void {
        if (this._items[index]) {
            this._items[index].status = status;
            this._onDidChangeTreeData.fire(undefined);
        }
    }
}

export function activate(context: vscode.ExtensionContext): void {
    const chatProvider = new ChatPanelProvider(context.extensionUri);
    const toolCallProvider = new ToolCallTreeProvider();

    context.subscriptions.push(
        vscode.window.registerWebviewViewProvider('claw.chatPanel', chatProvider),
        vscode.window.registerTreeDataProvider('claw.toolCalls', toolCallProvider),

        vscode.commands.registerCommand('claw.startChat', () => {
            vscode.commands.executeCommand('claw.chatPanel.focus');
        }),

        vscode.commands.registerCommand('claw.newSession', () => {
            sessionId = undefined;
            vscode.window.showInformationMessage('New Claw session started');
        }),

        vscode.commands.registerCommand('claw.approveToolCall', async () => {
            if (!sessionId) return;
            await sendJsonRpc('claw/approveTool', { sessionId, approved: true });
        }),

        vscode.commands.registerCommand('claw.denyToolCall', async () => {
            if (!sessionId) return;
            await sendJsonRpc('claw/approveTool', { sessionId, approved: false });
        }),

        vscode.commands.registerCommand('claw.showHistory', async () => {
            const resp = await sendJsonRpc('claw/getSession', { sessionId });
            if (resp.result) {
                const doc = await vscode.workspace.openTextDocument({
                    content: JSON.stringify(resp.result, null, 2),
                    language: 'json',
                });
                await vscode.window.showTextDocument(doc);
            }
        }),

        vscode.commands.registerCommand('claw.exportSession', async () => {
            const format = await vscode.window.showQuickPick(['markdown', 'html'], {
                placeHolder: 'Export format',
            });
            if (!format || !sessionId) return;
            vscode.window.showInformationMessage(`Exporting session as ${format}...`);
        }),
    );
}

export function deactivate(): void {
    sessionId = undefined;
}
