export type Project={id:string;name:string;role:'owner'|'editor'|'reader';created_at:string};
export type Item={id:string;project_id:string;kind:string;title:string;tags:string[];version:number;author:string;updated_at:string;size:number;trashed:boolean};
export type Attachment={id:string;upload_id:string;name:string;size:number;sha256:string;media_type:string};
export type Revision={item_id:string;project_id:string;kind:string;version:number;title:string;body:string;tags:string[];author:string;created_at:string;origin:string|null;attachments:Attachment[]};
export type PreparedFile={id:string;name:string;path:string;size:number};
export type Draft={id:string;project_id:string;kind:string;title:string;body:string;tags:string[];files:PreparedFile[];item_id:string|null;base_version:number|null;keep_upload_ids:string[];uploaded:Record<string,string>;status:string;error:string|null};
export type Download={id:string;item_id:string;version:number;file:Attachment;output:string;status:string;error:string|null};
export type Boot={profile:{server:string;username:string;user_id:string}|null;cache:Record<string,unknown>;drafts:Draft[];downloads:Download[];authenticated:boolean};
export type Page<T>={items:T[];next_cursor:number|null};
export function bytes(value:number){if(value<1024)return `${value} B`;if(value<1024**2)return `${(value/1024).toFixed(1)} KB`;if(value<1024**3)return `${(value/1024**2).toFixed(1)} MB`;return `${(value/1024**3).toFixed(2)} GB`;}
export function newDraft(project:string):Draft{return{id:crypto.randomUUID(),project_id:project,kind:'note',title:'',body:'',tags:[],files:[],item_id:null,base_version:null,keep_upload_ids:[],uploaded:{},status:'paused',error:null};}
export const date=(value:string)=>new Date(value).toLocaleString();
