// @vitest-environment jsdom
import React from 'react';
import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {render,screen,waitFor,cleanup} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import App from './App';
const native=vi.hoisted(()=>({invoke:vi.fn()}));
vi.mock('@tauri-apps/api/core',()=>({invoke:native.invoke}));
vi.mock('@tauri-apps/api/event',()=>({listen:vi.fn(async()=>()=>{})}));
vi.mock('@tauri-apps/api/webviewWindow',()=>({getCurrentWebviewWindow:()=>({onDragDropEvent:async()=>()=>{}})}));
vi.mock('@tauri-apps/plugin-deep-link',()=>({getCurrent:async()=>null,onOpenUrl:async()=>()=>{}}));
const project={id:'project',name:'Campaign',role:'owner',created_at:'2026-01-01T00:00:00Z'};
const revision={item_id:'item',project_id:'project',kind:'artifact',version:1,title:'Image delivered',body:'Output for campaign',tags:[],author:'Bob',created_at:'2026-01-01T00:00:00Z',origin:'MCP',attachments:[{id:'file',upload_id:'upload',name:'image.png',size:126*1024*1024,sha256:'a'.repeat(64),media_type:'image/png'}]};
beforeEach(()=>{
 native.invoke.mockReset();native.invoke.mockImplementation(async(command:string,args:any)=>{
  if(command==='boot')return{profile:{server:'https://example.com',username:'alice',user_id:'alice'},authenticated:true,cache:{},drafts:[],downloads:[]};
  if(command==='api'){
   if(args.path==='/projects')return{data:[project],cached:false};
   if(args.path.includes('/items?'))return{data:{items:[{id:'item',project_id:'project',kind:'artifact',title:'Image delivered',tags:[],version:1,author:'Bob',updated_at:'2026-01-01T00:00:00Z',size:126*1024*1024,trashed:false}],next_cursor:null},cached:false};
   if(args.path==='/items/item')return{data:revision,cached:false};
   if(args.path==='/items/item/revisions')return{data:{items:[{version:1,title:'Image delivered',author:'Bob',created_at:'2026-01-01T00:00:00Z'}],next_cursor:null},cached:false};
  }
  return null;
 });
 vi.spyOn(window,'confirm').mockReturnValue(true);
});
afterEach(()=>{cleanup();vi.restoreAllMocks();});
describe('manual transfers',()=>{
 it('opens the catalog and item without fetching previews or originals',async()=>{
  render(<App/>);await screen.findByText('Image delivered');await userEvent.click(screen.getByText('Image delivered'));await screen.findByText('image.png');
  expect(native.invoke.mock.calls.some(([command])=>['thumbnail','start_download','publish_draft','resume_download'].includes(command))).toBe(false);
 });
 it('requests a download only after an explicit click and size confirmation',async()=>{
  render(<App/>);await userEvent.click(await screen.findByText('Image delivered'));await userEvent.click(await screen.findByRole('button',{name:'Descargar'}));
  expect(window.confirm).toHaveBeenCalledWith('Descargar image.png (126.0 MB)?');
  await waitFor(()=>expect(native.invoke).toHaveBeenCalledWith('start_download',{itemId:'item',version:1,fileId:'file'}));
 });
 it('does not start a download when the user declines',async()=>{
  vi.mocked(window.confirm).mockReturnValue(false);render(<App/>);await userEvent.click(await screen.findByText('Image delivered'));await userEvent.click(await screen.findByRole('button',{name:'Descargar'}));
  expect(native.invoke.mock.calls.some(([command])=>command==='start_download')).toBe(false);
 });
});
