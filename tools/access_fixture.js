// Минимальные искусственные страницы Jet 4, достаточные для doc_view.
// Это НЕ полная база и не копия работы. Никаких исполняемых модулей.
module.exports = function accessDesignFixture() {
  const file = Buffer.alloc(9 * 4096);
  const page = i => file.subarray(4096*i, 4096*(i+1));
  const word = x => {const b = Buffer.alloc(2); b.writeUInt16LE(x); return b;};
  const long = x => {const b = Buffer.alloc(4); b.writeUInt32LE(x); return b;};
  const text = s => Buffer.from(s,"utf16le");
  const join = (...items) => Buffer.concat(items);
  const add = (p, data) => {
    const i = p.readUInt16LE(12);
    const offset = (i ? p.readUInt16LE(12+2*i) : 4096) - data.length;
    if (offset<16+2*i) throw Error("Переполнение страницы тестовой базы");
    p.writeUInt16LE(i+1,12);
    p.writeUInt16LE(offset,14+2*i);
    data.copy(p,offset);
  };
  const row = (prefix,...fields) => {
    const offsets = [prefix.length];
    for (const data of fields) offsets.push(offsets.at(-1)+data.length);
    return join(prefix,...fields,...offsets.reverse().map(word),word(fields.length),Buffer.from([255]));
  };
  file.write("Standard ACE DB",4); file[20] = 2;
  page(3)[0] = 1;
  for(const i of [2,5]) {
    const def = page(i), data=page(i+2);
    def[0] = 2; def.writeUInt32LE(3*256+(i===2?0:1),55);
    add(page(3),join(Buffer.alloc(5),Buffer.from([1<<(i+2)])));
    data[0] = 1; data.writeUInt32LE(i,4);
  }
  const object = "Заказы";
  const catalogue = (id,type,name) => add(page(4), row(join(word(4),long(id),long(1),word(type)),text(name)));
  catalogue(5,1,"MSysAccessStorage");
  catalogue(101,0x8000,object);
  catalogue(102,0x8004,object);
  const def = page(5);
  def.writeUInt16LE(5,45);
  let at = 63 + 25*5;
  ["Id","Name","ParentId","Type","Lv"].forEach((name,i)=>{
    def[63+25*i] = [4,10,4,4,11][i];
    def.writeUInt16LE(i,63+25*i+7);
    at+=join(word(text(name).length),text(name)).copy(def,at);
  });
  const folder = (id,parent,name,data) => add(page(7), row(word(5),long(id),text(name),long(parent),long(data?2:1),data||Buffer.alloc(0)));
  const entry = (id,value,end=1) => {
    const data=typeof value==="number"?word(value):text(value);
    return join(word(id), long(typeof value==="number"?3:12),long(0),long(data.length),data,long(end));
  };
  const node = type => join(word(type),long(0));
  const blob = (kind,title,controls) => join(word(21),word(20),long(0),node(kind),entry(17,title),entry(150,6000,254),
    node(152),entry(44,2400,255),word(controls.length),...controls);
  const dir = join(long(0),Buffer.from([4,text(object).length+4]),text(object),word(0),word(0));
  const inline = b => join(long(0x80000000+b.length),long(0),long(0),b);
  folder(1,1,"MSysAccessStorage_ROOT");
  folder(2,1,"Forms"); folder(3,1,"Reports");
  folder(4,2,"\x03DirData",inline(dir)); folder(5,3,"\x03DirData",inline(dir));
  folder(6,2,"0"); folder(7,3,"0");
  const form = blob(150,"Приём заказа",[
    join(node(109),entry(54,1500),entry(27,"Сумма",254),node(100),entry(17,"<b>Итого</b>",253)),
    join(node(104),entry(141,450),entry(17,"Принять",253))
  ]);
  folder(8,6,"Blob",inline(form));
  const report = blob(151,"Итог за месяц",[join(node(100),entry(17,"Оборот",253))]);
  // Отдельное значение LVAL на странице 8.
  page(8)[0]=1; page(8).write("LVAL",4); add(page(8),report);
  folder(9,7,"Blob",join(long(0x40000000+report.length),long(8*256),long(0)));
  return file;
};
