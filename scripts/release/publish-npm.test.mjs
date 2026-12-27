import {test} from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import {publishGroup,verifyInstall} from './publish-npm.mjs';

async function fixture(fn) {
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),'jazyk publish '));
 const names=['jazyk-test-arm64','jazyk-test-x64'];
 const bytes=Buffer.from('release tarball fixture');
 const integrity='sha512-'+crypto.createHash('sha512').update(bytes).digest('base64');
 for(const name of names) fs.writeFileSync(path.join(dir,`${name}-0.2.0.tgz`),bytes);
 try {await fn({dir,names,integrity});}finally{fs.rmSync(dir,{recursive:true,force:true});}
}
const missing={ok:false,status:404};
const present=integrity=>({ok:true,status:200,json:async()=>({dist:{integrity}})});
test('all platform publishes precede scanning waits longer than one minute',()=>fixture(async({dir,names,integrity})=>{
 let time=0;const submitted=[];const calls=new Map();
 await publishGroup(names,{version:'0.2.0',dir,log:()=>{},now:()=>time,sleep:async ms=>{time+=ms;},runNpm:args=>submitted.push(path.basename(args[1])),fetchImpl:async url=>{
  const count=(calls.get(url)||0)+1;calls.set(url,count);
  if(count>1) assert.equal(submitted.length,names.length);
  return time<90000?missing:present(integrity);
 }});
 assert.equal(submitted.length,2);assert.equal(time,90000);
}));
test('existing versions must match exact tarball integrity',()=>fixture(async({dir,names})=>{
 let published=false;
 await assert.rejects(publishGroup(names,{version:'0.2.0',dir,fetchImpl:async()=>present('wrong bytes'),runNpm:()=>{published=true;}}),/different bytes/);
 assert.equal(published,false);
}));
test('processing timeout fails without claiming package availability',()=>fixture(async({dir,names})=>{
 let time=0;
 await assert.rejects(publishGroup(names,{version:'0.2.0',dir,fetchImpl:async()=>missing,runNpm:()=>{},log:()=>{},now:()=>time,sleep:async ms=>{time+=ms;},timeoutMs:20000}),/wait for public visibility before retrying/);
 assert.equal(time,20000);
}));
test('the install check waits for the version list with a fresh cache each time',async()=>{
 let time=0;const caches=[];
 await verifyInstall({version:'0.2.0',cache:'cache',log:()=>{},now:()=>time,sleep:async ms=>{time+=ms;},runNpm:args=>{
  caches.push(args[args.indexOf('--cache')+1]);
  if(caches.length<3) throw new Error('No matching version found');
 }});
 assert.equal(new Set(caches).size,3);assert.equal(time,30000);
});
test('the install check fails when the version never appears',async()=>{
 let time=0;
 await assert.rejects(verifyInstall({version:'0.2.0',cache:'cache',log:()=>{},now:()=>time,sleep:async ms=>{time+=ms;},timeoutMs:30000,runNpm:()=>{throw new Error('No matching version found');}}),/No matching version/);
 assert.equal(time,30000);
});
